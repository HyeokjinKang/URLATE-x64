//! What the API sends.

use super::client::{Freshness, Link};
use super::http::NetError;
use serde::{Deserialize, Deserializer};

pub const DIFFICULTY_NAMES: [&str; 3] = ["EZ", "MID", "HARD"];

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub name: String,
    pub file_name: String,
    #[serde(default)]
    pub producer: String,
    #[serde(default)]
    pub bpm: f64,
    /// Level of every difficulty, 0 when there is no chart
    #[serde(default, deserialize_with = "levels")]
    pub difficulty: [u32; 3],
    #[serde(default)]
    pub original_name: String,
}

/// The levels arrive as a JSON array inside a string.
fn levels<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u32; 3], D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    let list = match &value {
        serde_json::Value::String(text) => serde_json::from_str(text).unwrap_or_default(),
        serde_json::Value::Array(list) => list.clone(),
        _ => Vec::new(),
    };
    Ok(std::array::from_fn(|i| list.get(i).and_then(serde_json::Value::as_f64).unwrap_or(0.0) as u32))
}

impl Track {
    pub fn title(&self, uses_original: bool) -> &str {
        if uses_original && !self.original_name.is_empty() { &self.original_name } else { &self.name }
    }
}

#[derive(Deserialize)]
struct Tracks {
    tracks: Vec<Track>,
}

#[derive(Deserialize)]
struct Picture {
    picture: Option<String>,
}

impl Link {
    pub fn tracks(&self) -> Result<Vec<Track>, NetError> {
        self.get_kept_json::<Tracks>("/tracks").map(|answer| answer.tracks)
    }

    pub fn album(&self, file_name: &str, resolution: u32) -> Result<image::RgbaImage, NetError> {
        let bytes = self.file(&format!("/albums/{resolution}/{file_name}.webp"), Freshness::Days(30))?;
        image::load_from_memory(&bytes).map(|image| image.to_rgba8()).map_err(|_| NetError::BadBody)
    }

    /// Profile picture of a player, by nickname.
    pub fn picture_of(&self, nickname: &str) -> Result<image::RgbaImage, NetError> {
        let path = format!("/profilePic/{}", super::http::encode(nickname));
        let answer: Picture = self.get_kept_json(&path)?;
        self.picture(&answer.picture.ok_or(NetError::Status(404))?)
    }

    pub fn picture(&self, url: &str) -> Result<image::RgbaImage, NetError> {
        let bytes = self.fetch(url, Freshness::Days(1))?;
        image::load_from_memory(&bytes).map(|image| image.to_rgba8()).map_err(|_| NetError::BadBody)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tracks() {
        let text = r#"{"name":"A","fileName":"a","producer":"P","bpm":130,"difficulty":"[1,0,12]","originalName":"가"}"#;
        let track: Track = serde_json::from_str(text).unwrap();
        assert_eq!(track.difficulty, [1, 0, 12]);
        assert_eq!((track.title(true), track.title(false)), ("가", "A"));
    }
}
