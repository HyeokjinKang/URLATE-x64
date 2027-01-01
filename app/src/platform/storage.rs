//! Files of the player: settings, records, the session and the download cache.

use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use std::{fs, io, slice};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::{PCWSTR, w};

const CACHE_LIMIT: u64 = 2 << 30;

#[derive(Debug, Clone)]
pub struct Storage {
    root: PathBuf,
}

impl Storage {
    /// Under %LOCALAPPDATA%, or `root` when given.
    pub fn open(root: Option<PathBuf>) -> Self {
        let root = root.unwrap_or_else(|| {
            std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("URLATE")
        });
        let _ = fs::create_dir_all(root.join("cache"));
        Self { root }
    }

    #[cfg(test)]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /* ---- JSON documents ----------------------------------------------------- */

    pub fn load<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_slice(&fs::read(self.root.join(name)).ok()?).ok()
    }

    pub fn save<T: Serialize>(&self, name: &str, value: &T) {
        if let Ok(bytes) = serde_json::to_vec_pretty(value) {
            let _ = write_whole(&self.root.join(name), &bytes);
        }
    }

    pub fn remove(&self, name: &str) {
        let _ = fs::remove_file(self.root.join(name));
    }

    /* ---- Secrets --------------------------------------------------------------- */

    /// Encrypted for the Windows account of the player.
    pub fn save_secret(&self, name: &str, secret: &str) {
        if let Some(bytes) = protect(secret.as_bytes()) {
            let _ = write_whole(&self.root.join(name), &bytes);
        }
    }

    pub fn load_secret(&self, name: &str) -> Option<String> {
        String::from_utf8(unprotect(&fs::read(self.root.join(name)).ok()?)?).ok()
    }

    /* ---- Downloads --------------------------------------------------------------- */

    fn cached_path(&self, url: &str) -> PathBuf {
        let name: String = Sha256::digest(url).iter().take(16).map(|b| format!("{b:02x}")).collect();
        self.root.join("cache").join(name)
    }

    pub fn cached(&self, url: &str) -> Option<Vec<u8>> {
        fs::read(self.cached_path(url)).ok()
    }

    pub fn cached_tag(&self, url: &str) -> Option<String> {
        fs::read_to_string(self.cached_path(url).with_extension("tag")).ok()
    }

    /// Time since the copy was last known to be current.
    pub fn cached_age(&self, url: &str) -> Option<Duration> {
        let modified = fs::metadata(self.cached_path(url)).ok()?.modified().ok()?;
        Some(SystemTime::now().duration_since(modified).unwrap_or_default())
    }

    pub fn keep(&self, url: &str, bytes: &[u8], tag: Option<&str>) {
        let path = self.cached_path(url);
        if write_whole(&path, bytes).is_ok() {
            let _ = match tag {
                Some(tag) => fs::write(path.with_extension("tag"), tag),
                None => fs::remove_file(path.with_extension("tag")),
            };
        }
    }

    pub fn touch(&self, url: &str) {
        if let Ok(file) = fs::File::options().append(true).open(self.cached_path(url)) {
            let _ = file.set_modified(SystemTime::now());
        }
    }

    /// Delete the oldest downloads above the size limit.
    pub fn trim_cache(&self) {
        let Ok(entries) = fs::read_dir(self.root.join("cache")) else { return };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let meta = entry.metadata().ok()?;
                Some((meta.modified().ok()?, meta.len(), entry.path()))
            })
            .collect();
        files.sort_unstable();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        for (_, size, path) in files {
            if total <= CACHE_LIMIT {
                break;
            }
            if fs::remove_file(path).is_ok() {
                total -= size;
            }
        }
    }
}

/// Write beside the file and swap it in, so that a crash leaves the old one.
pub fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let number = std::thread::current().id();
    let part = path.with_extension(format!("{number:?}.part").replace(['(', ')'], ""));
    fs::write(&part, bytes)?;
    fs::rename(&part, path).inspect_err(|_| {
        let _ = fs::remove_file(&part);
    })
}

/* ---- Data protection ------------------------------------------------------------- */

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() }
}

/// # Safety
/// `blob` must have been filled in by the data protection API.
unsafe fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    // SAFETY: the API returns `cbData` bytes that are freed with LocalFree.
    unsafe {
        let bytes = slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(blob.pbData.cast())));
        bytes
    }
}

fn protect(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the input outlives the call and the output is taken over once.
    unsafe {
        CryptProtectData(&blob(bytes), w!("URLATE"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        Some(take(out))
    }
}

fn unprotect(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as above
    unsafe {
        CryptUnprotectData(&blob(bytes), None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        Some(take(out))
    }
}

/// Open an address in the default browser.
pub fn open_in_browser(url: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return;
    }
    // SAFETY: the strings outlive the call.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &windows::core::HSTRING::from(url),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary(name: &str) -> Storage {
        let root = std::env::temp_dir().join(format!("urlate-test-{name}-{}", std::process::id()));
        Storage::open(Some(root))
    }

    #[test]
    fn keeps_secrets_unreadable_on_disk() {
        let storage = temporary("secret");
        storage.save_secret("session", "s:secret-cookie");
        assert_eq!(storage.load_secret("session").as_deref(), Some("s:secret-cookie"));
        let raw = fs::read(storage.root().join("session")).unwrap();
        assert!(!raw.windows(13).any(|w| w == b"secret-cookie"));
        let _ = fs::remove_dir_all(storage.root());
    }

    #[test]
    fn remembers_downloads() {
        let storage = temporary("cache");
        let url = "https://example.com/a.webp";
        assert!(storage.cached(url).is_none());
        storage.keep(url, b"image", Some("\"tag\""));
        assert_eq!(storage.cached(url).as_deref(), Some(&b"image"[..]));
        assert_eq!(storage.cached_tag(url).as_deref(), Some("\"tag\""));
        assert!(storage.cached_age(url).unwrap() < Duration::from_secs(60));
        let _ = fs::remove_dir_all(storage.root());
    }
}
