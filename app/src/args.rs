//! Command line of the game.

use crate::lang::Language;
use crate::net::client::Addresses;
use std::path::PathBuf;

#[derive(Debug, Default)]
pub struct Args {
    pub addresses: Addresses,
    /// Folder for settings and downloads
    pub data: Option<PathBuf>,
    pub window: Option<(i32, i32)>,
    pub language: Option<Language>,
    /// Render on the processor
    pub is_warp: bool,
    /// Commands that play the game by themselves, see `script`
    pub script: Option<PathBuf>,
}

impl Args {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Self {
        let mut parsed = Self::default();
        while let Some(name) = args.next() {
            let addresses = &mut parsed.addresses;
            match name.as_str() {
                "--warp" => parsed.is_warp = true,
                "--window" => {
                    parsed.window = args.next().and_then(|size| {
                        let (width, height) = size.split_once('x')?;
                        Some((width.parse().ok()?, height.parse().ok()?))
                    });
                }
                "--data" => parsed.data = args.next().map(PathBuf::from),
                "--script" => parsed.script = args.next().map(PathBuf::from),
                "--lang" => parsed.language = args.next().and_then(|code| Language::from_code(&code)),
                "--site" | "--api" | "--cdn" | "--game" | "--mirai" | "--releases" | "--origin" => {
                    let Some(value) = args.next() else { break };
                    let slot = match name.as_str() {
                        "--site" => &mut addresses.site,
                        "--api" => &mut addresses.api,
                        "--cdn" => &mut addresses.cdn,
                        "--game" => &mut addresses.game,
                        "--mirai" => &mut addresses.mirai,
                        "--releases" => &mut addresses.releases,
                        _ => &mut addresses.origin,
                    };
                    *slot = value.trim_end_matches('/').to_owned();
                }
                _ => {}
            }
        }
        parsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_options() {
        let line = "--window 1280x720 --api http://127.0.0.1:1/ --warp --lang ko --unknown";
        let args = Args::parse(line.split(' ').map(String::from));
        assert_eq!(args.window, Some((1280, 720)));
        assert_eq!(args.addresses.api, "http://127.0.0.1:1");
        assert_eq!(args.addresses.cdn, Addresses::default().cdn);
        assert!(args.is_warp);
        assert_eq!(args.language, Some(Language::Korean));
    }
}
