//! Newer versions of the game, which are published as releases on GitHub.

use crate::app::Game;
use crate::net::client::{Client, Freshness, Link, Task};
use crate::platform::storage::open_in_browser;
use crate::ui::dialog::Question;
use semver::Version;
use serde::Deserialize;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const QUESTION: &str = "update";

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    assets: Vec<serde::de::IgnoredAny>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Update {
    version: Version,
    /// Page with the download
    url: String,
}

pub struct Updates {
    search: Task<Option<Update>>,
    /// The player has seen the notice since the start of the game
    is_answered: bool,
}

impl Updates {
    pub fn search(client: &Client) -> Self {
        Self { search: client.run(find), is_answered: false }
    }
}

fn find(link: &Link) -> Option<Update> {
    let releases = link.fetch(&link.addresses.releases, Freshness::Checked).ok()?;
    newest(&releases, &Version::parse(CURRENT).ok()?)
}

/// The newest release above the current version. Pre-releases count as well, which GitHub leaves out of its "latest" one.
fn newest(releases: &[u8], current: &Version) -> Option<Update> {
    let releases: Vec<Release> = serde_json::from_slice(releases).ok()?;
    releases
        .into_iter()
        .filter(|release| !release.assets.is_empty())
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.trim_start_matches('v')).ok()?;
            Some(Update { version, url: release.html_url })
        })
        .filter(|update| update.version.cmp_precedence(current).is_gt())
        .max_by(|a, b| a.version.cmp_precedence(&b.version))
}

impl Game {
    /// Tell about a newer version, once after the start.
    pub fn offer_update(&mut self, is_time: bool) {
        if self.updates.is_answered {
            return;
        }
        let Some(Some(update)) = self.updates.search.poll() else { return };
        if let Some(answer) = self.dialog.take(QUESTION) {
            self.updates.is_answered = true;
            if answer.button == Some(0) {
                open_in_browser(&update.url);
            }
        } else if is_time && !self.dialog.is_open() {
            let text = |key: &str| self.lang.get(key).to_owned();
            let question = Question {
                title: text("update_title"),
                message: text("update_message")
                    .replace("{current}", CURRENT)
                    .replace("{latest}", &update.version.to_string()),
                buttons: vec![text("update_open"), text("update_later")],
                is_waiting: true,
                ..Default::default()
            };
            self.dialog.ask(self.now, QUESTION, question);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn newest_of(tags: &[&str], current: &str) -> Option<String> {
        let releases: Vec<_> = tags
            .iter()
            .map(|tag| {
                // The mark stands for a release without files
                let assets =
                    if tag.ends_with('!') { vec![] } else { vec![serde_json::json!({ "name": "urlate.exe" })] };
                let tag = tag.trim_end_matches('!');
                serde_json::json!({ "tag_name": tag, "html_url": tag, "prerelease": true, "assets": assets })
            })
            .collect();
        let bytes = serde_json::to_vec(&releases).unwrap();
        newest(&bytes, &Version::parse(current).unwrap()).map(|update| update.url)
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
        assert_eq!(newest_of(&["nightly", "v0.2.0!"], "0.1.0"), None);
        assert_eq!(newest(b"{\"message\":\"Not Found\"}", &Version::new(0, 1, 0)), None);
    }
}
