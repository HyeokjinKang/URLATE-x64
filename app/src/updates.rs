//! Newer versions of the game, which are published as releases on GitHub with the installer that `installer` makes.

use crate::app::Game;
use crate::net::client::{Client, Freshness, Link, Task};
use crate::net::http::Request;
use crate::platform::storage::{open_in_browser, write_whole};
use crate::ui::dialog::Question;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::{env, fs, io};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const QUESTION: &str = "update";
/// Holds the installer until the new version has started
const FOLDER: &str = "update";

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    assets: Vec<Asset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    /// `sha256:` and the sum in hex. GitHub works it out when the file is uploaded.
    digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Update {
    version: Version,
    /// Page with the download
    page: String,
    setup: Asset,
}

/// An installer on its way.
struct Loading {
    setup: Task<Option<PathBuf>>,
    read: Arc<AtomicU64>,
}

enum Stage {
    Found,
    Loading(Loading),
    Failed,
}

#[derive(Debug, Clone, Copy)]
enum Choice {
    Install,
    OpenPage,
    Quit,
}

pub struct Updates {
    /// The update, and whether installing it was tried before
    search: Task<Option<(Update, bool)>>,
    stage: Stage,
}

impl Updates {
    pub fn search(client: &Client) -> Self {
        Self { search: client.run(find), stage: Stage::Found }
    }
}

fn find(link: &Link) -> Option<(Update, bool)> {
    let releases = link.fetch(&link.addresses.releases, Freshness::Checked).ok()?;
    let folder = link.storage.root().join(FOLDER);
    let Some(update) = newest(&releases, &Version::parse(CURRENT).ok()?) else {
        let _ = fs::remove_dir_all(folder);
        return None;
    };
    let was_tried = folder.join(setup_name(&update.version)).exists();
    Some((update, was_tried))
}

/// Name of the installer, which `installer/urlate.iss` gives it from the version inside the game.
fn setup_name(version: &Version) -> String {
    format!("URLATE-v{version}-windows-x64-setup.exe")
}

/// The newest release above the current version. Pre-releases count as well, which GitHub leaves out of its "latest" one.
///
/// A release without the installer of its own version is left out: nobody could get past it.
fn newest(releases: &[u8], current: &Version) -> Option<Update> {
    let releases: Vec<Release> = serde_json::from_slice(releases).ok()?;
    releases
        .into_iter()
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.trim_start_matches('v')).ok()?;
            let name = setup_name(&version);
            let setup = release.assets.into_iter().find(|asset| asset.name == name && asset.digest.is_some())?;
            Some(Update { version, page: release.html_url, setup })
        })
        .filter(|update| update.version.cmp_precedence(current).is_gt())
        .max_by(|a, b| a.version.cmp_precedence(&b.version))
}

fn is_intact(setup: &Asset, bytes: &[u8]) -> bool {
    let sum: String = Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    setup.digest.as_deref().and_then(|digest| digest.strip_prefix("sha256:")) == Some(&*sum)
}

/// Download the installer, or take the one of the last try.
fn load(link: &Link, update: &Update, read: &AtomicU64) -> Option<PathBuf> {
    let setup = &update.setup;
    let folder = link.storage.root().join(FOLDER);
    let path = folder.join(setup_name(&update.version));
    if fs::read(&path).is_ok_and(|bytes| is_intact(setup, &bytes)) {
        return Some(path);
    }
    let request = Request { method: "GET", url: &setup.browser_download_url, ..Request::default() };
    let response = link.http.send_watched(&request, |bytes| read.store(bytes as u64, Relaxed)).ok()?;
    if !response.is_ok() || !is_intact(setup, &response.body) {
        return None;
    }
    fs::create_dir_all(&folder).ok()?;
    write_whole(&path, &response.body).ok()?;
    Some(path)
}

/// Start the installer, which waits for this game to end and starts the new one.
fn install(setup: &Path, language: &str) -> io::Result<()> {
    let mut log = std::ffi::OsString::from("/LOG=");
    log.push(setup.with_extension("log"));
    Command::new(setup)
        .args(["/UPDATE=yes", "/SILENT", "/NOCANCEL", "/NORESTART"])
        .arg(format!("/LANG={language}"))
        .arg(log)
        .current_dir(env::temp_dir())
        .spawn()
        .map(|_| ())
}

impl Game {
    /// Let nobody past the menu with an old version: the player gets the new one or quits.
    pub fn require_update(&mut self) {
        let Some(Some((update, was_tried))) = self.updates.search.poll() else { return };
        let stage = &mut self.updates.stage;
        if let Stage::Loading(loading) = stage {
            loading.setup.poll();
            if loading.setup.is_running() {
                let share = loading.read.load(Relaxed) as f32 / update.setup.size.max(1) as f32;
                self.dialog.set_progress(QUESTION, share);
            } else {
                let setup = loading.setup.take().flatten();
                if setup.is_some_and(|setup| install(&setup, self.lang.language.code()).is_ok()) {
                    self.is_quitting = true;
                    return;
                }
                *stage = Stage::Failed;
                self.dialog.close(self.now, QUESTION);
            }
        }

        let has_failed = matches!(stage, Stage::Failed) || (matches!(stage, Stage::Found) && *was_tried);
        let (title, message, buttons): (_, _, &[_]) = match stage {
            // A button here would be under the pointer of a double click
            Stage::Loading(_) => ("update_loading_title", "update_loading", &[]),
            _ if has_failed => (
                "update_failed_title",
                "update_failed",
                &[("update_retry", Choice::Install), ("update_page", Choice::OpenPage), ("quit", Choice::Quit)],
            ),
            _ => ("update_title", "update_message", &[("update_open", Choice::Install), ("quit", Choice::Quit)]),
        };
        if let Some(answer) = self.dialog.take(QUESTION) {
            match answer.button.and_then(|i| buttons.get(i)).map_or(Choice::Quit, |button| button.1) {
                Choice::Install => {
                    let (update, read) = (update.clone(), Arc::<AtomicU64>::default());
                    let counter = read.clone();
                    let setup = self.client.run(move |link| load(link, &update, &counter));
                    *stage = Stage::Loading(Loading { setup, read });
                }
                Choice::OpenPage => {
                    open_in_browser(&update.page);
                    // A running game would keep the installer waiting
                    self.is_quitting = true;
                }
                Choice::Quit => self.is_quitting = true,
            }
        } else if !self.dialog.is_asking(QUESTION) {
            let text = |key: &str| self.lang.get(key).to_owned();
            let question = Question {
                title: text(title),
                message: text(message).replace("{current}", CURRENT).replace("{latest}", &update.version.to_string()),
                buttons: buttons.iter().map(|button| text(button.0)).collect(),
                is_waiting: true,
                is_required: true,
                progress: matches!(stage, Stage::Loading(_)).then_some(0.0),
                ..Default::default()
            };
            self.dialog.ask(self.now, QUESTION, question);
            self.ui.is_blocked = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(name: &str, digest: Option<&str>) -> serde_json::Value {
        serde_json::json!({ "name": name, "browser_download_url": "", "size": 1, "digest": digest })
    }

    fn newest_in(releases: &[(&str, Vec<serde_json::Value>)], current: &str) -> Option<String> {
        let releases: Vec<_> = releases
            .iter()
            .map(|(tag, assets)| serde_json::json!({ "tag_name": tag, "html_url": tag, "prerelease": true, "assets": assets }))
            .collect();
        let bytes = serde_json::to_vec(&releases).unwrap();
        newest(&bytes, &Version::parse(current).unwrap()).map(|update| update.page)
    }

    /// Releases with the installer each of them should have
    fn newest_of(tags: &[&str], current: &str) -> Option<String> {
        let releases: Vec<_> = tags
            .iter()
            .map(|tag| (*tag, vec![setup(&format!("URLATE-{tag}-windows-x64-setup.exe"), Some("sha256:00"))]))
            .collect();
        newest_in(&releases, current)
    }

    #[test]
    fn finds_the_newest_version() {
        assert_eq!(newest_of(&["v0.9.0", "v0.10.0", "v0.2.0"], "0.1.0").as_deref(), Some("v0.10.0"));
        assert_eq!(newest_of(&["v1.0.0-beta.2", "v1.0.0-beta.10"], "0.1.0").as_deref(), Some("v1.0.0-beta.10"));
        assert_eq!(newest_of(&["v1.0.0", "v1.0.0-beta.1"], "1.0.0-beta.1").as_deref(), Some("v1.0.0"));
    }

    #[test]
    fn is_silent_without_a_newer_version() {
        assert_eq!(newest_of(&["v0.1.0"], "0.1.0"), None);
        assert_eq!(newest_of(&["v0.1.0", "v0.2.0-beta"], "0.2.0"), None);
        assert_eq!(newest_of(&["nightly"], "0.1.0"), None);
        assert_eq!(newest(b"{\"message\":\"Not Found\"}", &Version::new(0, 1, 0)), None);
    }

    #[test]
    fn leaves_out_releases_that_cannot_be_installed() {
        let only = |assets| newest_in(&[("v0.2.0", assets)], "0.1.0");
        assert_eq!(only(vec![]), None);
        assert_eq!(only(vec![setup("URLATE-v0.2.0-windows-x64.exe", Some("sha256:00"))]), None);
        // Built before the version was raised
        assert_eq!(only(vec![setup("URLATE-v0.1.0-windows-x64-setup.exe", Some("sha256:00"))]), None);
        assert_eq!(only(vec![setup("URLATE-v0.2.0-windows-x64-setup.exe", None)]), None);
    }

    #[test]
    fn checks_the_download() {
        let sum = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let asset = |digest: &str| Asset {
            name: String::new(),
            browser_download_url: String::new(),
            size: 3,
            digest: Some(digest.to_owned()),
        };
        assert!(is_intact(&asset(sum), b"abc"));
        assert!(!is_intact(&asset(sum), b"abd"));
        assert!(!is_intact(&asset(&sum.replace("sha256:", "")), b"abc"));
    }
}
