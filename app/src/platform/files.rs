//! The dialogs of Windows that pick a file. They run on their own thread so that the game keeps drawing.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog,
    SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, Interface, Result, w};

/// A dialog that is open.
pub struct Picking(Receiver<Option<PathBuf>>);

#[derive(Debug, PartialEq)]
pub enum Picked {
    NotYet,
    File(PathBuf),
    Canceled,
}

impl Picking {
    pub fn take(&self) -> Picked {
        match self.0.try_recv() {
            Ok(Some(path)) => Picked::File(path),
            Err(TryRecvError::Empty) => Picked::NotYet,
            Ok(None) | Err(TryRecvError::Disconnected) => Picked::Canceled,
        }
    }
}

/// Pick a JSON file to open, or the place for a new one when a name is given.
pub fn pick(window: HWND, name: Option<String>) -> Picking {
    let (sender, receiver) = channel();
    let window = window.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: COM is used on this thread only, between the two calls.
        unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() {
                let _ = sender.send(show(HWND(window as *mut _), name).ok());
                CoUninitialize();
            }
        }
    });
    Picking(receiver)
}

/// # Safety
/// COM has to be initialized on this thread.
unsafe fn show(window: HWND, name: Option<String>) -> Result<PathBuf> {
    // SAFETY: the strings outlive the calls, and the path is freed after it was copied.
    unsafe {
        let dialog: IFileDialog = if name.is_some() {
            CoCreateInstance::<_, IFileSaveDialog>(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?.cast()?
        } else {
            CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?.cast()?
        };
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("URLATE Pattern"), pszSpec: w!("*.json") }])?;
        dialog.SetDefaultExtension(w!("json"))?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM)?;
        if let Some(name) = name {
            dialog.SetFileName(&HSTRING::from(name))?;
        }
        dialog.Show(Some(window))?;
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(PathBuf::from(text?))
    }
}
