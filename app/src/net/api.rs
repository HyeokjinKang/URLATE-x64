//! What the API sends.

use super::client::{Freshness, Link};
use super::http::{NetError, encode};
use image::RgbaImage;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::HashMap;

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
    numbers(deserializer).map(|list| list.map(|number| number as u32))
}

fn numbers<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[f64; 3], D::Error> {
    let list: Vec<Value> = unpack(&Value::deserialize(deserializer)?);
    Ok(std::array::from_fn(|i| list.get(i).map_or(0.0, number_of)))
}

/// A list that may be written as JSON inside a string.
fn list<'de, T: DeserializeOwned, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
    Ok(unpack(&Value::deserialize(deserializer)?))
}

fn unpack<T: DeserializeOwned>(value: &Value) -> Vec<T> {
    match value {
        Value::String(text) => serde_json::from_str(text).unwrap_or_default(),
        value => Vec::deserialize(value).unwrap_or_default(),
    }
}

/// Columns that MySQL returns as text arrive as strings.
fn number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    Value::deserialize(deserializer).map(|value| number_of(&value))
}

fn number_of(value: &Value) -> f64 {
    match value {
        Value::String(text) => text.trim().parse().unwrap_or(0.0),
        Value::Bool(is_on) => f64::from(u8::from(*is_on)),
        value => value.as_f64().unwrap_or(0.0),
    }
}

impl Track {
    pub fn title(&self, uses_original: bool) -> &str {
        if uses_original && !self.original_name.is_empty() { &self.original_name } else { &self.name }
    }

    pub fn has_pattern(&self, difficulty: usize) -> bool {
        self.difficulty[difficulty] != 0
    }
}

/// Figures of a track, per difficulty.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct TrackInfo {
    #[serde(default, deserialize_with = "number")]
    pub bpm: f64,
    #[serde(default, deserialize_with = "numbers")]
    pub bullet_density: [f64; 3],
    #[serde(default, deserialize_with = "numbers")]
    pub note_density: [f64; 3],
    #[serde(default, deserialize_with = "numbers")]
    pub speed: [f64; 3],
}

/// Best play of one difficulty.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    #[serde(default)]
    pub rank: String,
    #[serde(default, deserialize_with = "number")]
    pub record: f64,
    /// 1: clear, 2: full combo, 4: all perfect
    #[serde(default, deserialize_with = "number")]
    pub medal: f64,
    #[serde(default, deserialize_with = "number")]
    pub maxcombo: f64,
}

pub type Records = HashMap<String, [Option<Record>; 3]>;

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Score {
    pub nickname: String,
    #[serde(default, deserialize_with = "number")]
    pub record: f64,
}

/// Scores of one chart, best first.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Board {
    pub results: Vec<Score>,
    /// Place of the player, 0 without a record
    #[serde(default, deserialize_with = "number")]
    pub rank: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ranked {
    pub nickname: String,
    #[serde(default, deserialize_with = "number")]
    pub rating: f64,
    #[serde(default)]
    pub picture: Option<String>,
    #[serde(default, deserialize_with = "number")]
    pub accuracy: f64,
    #[serde(default, deserialize_with = "number")]
    pub score_sum: f64,
    #[serde(default, deserialize_with = "number")]
    pub explicit: f64,
}

/// The player who is signed in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct User {
    pub nickname: String,
    #[serde(default)]
    pub settings: String,
    #[serde(default, deserialize_with = "list")]
    pub skins: Vec<String>,
    /// 3 until the tutorial was played or declined
    #[serde(default, deserialize_with = "number")]
    pub tutorial: f64,
    #[serde(default)]
    pub picture: Option<String>,
    #[serde(default, deserialize_with = "number")]
    pub explicit: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub nickname: String,
    pub picture: Option<String>,
    pub background: Option<String>,
    #[serde(deserialize_with = "number")]
    pub alias: f64,
    #[serde(deserialize_with = "number")]
    pub rating: f64,
    #[serde(deserialize_with = "list")]
    pub rank_history: Vec<f64>,
    #[serde(deserialize_with = "list")]
    pub banner: Vec<String>,
    #[serde(deserialize_with = "number")]
    pub score_sum: f64,
    #[serde(deserialize_with = "number")]
    pub accuracy: f64,
    #[serde(deserialize_with = "number")]
    pub playtime: f64,
    #[serde(rename = "1stNum", deserialize_with = "number")]
    pub firsts: f64,
    #[serde(deserialize_with = "number")]
    pub ap: f64,
    #[serde(deserialize_with = "number")]
    pub fc: f64,
    #[serde(deserialize_with = "number")]
    pub clear: f64,
    #[serde(deserialize_with = "list")]
    pub owned_alias: Vec<usize>,
    /// 1: picture, 2: background
    #[serde(deserialize_with = "number")]
    pub explicit: f64,
    #[serde(skip)]
    pub rank: f64,
}

/// A finished play as listed in a profile.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Played {
    pub filename: String,
    #[serde(deserialize_with = "number")]
    pub record: f64,
    /// Counted from 1
    #[serde(deserialize_with = "number")]
    pub difficulty: f64,
    pub date: String,
    pub judge: String,
    #[serde(deserialize_with = "number")]
    pub accuracy: f64,
    #[serde(deserialize_with = "number")]
    pub rating: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Notice {
    pub date: String,
    pub title: String,
    pub url: String,
}

/// Entry of a member of the team: the first holds the name, the others links.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct TeamEntry {
    pub name: String,
    pub position: String,
    pub profile: String,
    pub quote: String,
    pub icon: String,
    pub content: String,
}

#[derive(Deserialize)]
struct Results<T> {
    results: Vec<T>,
}

fn decode(bytes: &[u8]) -> Result<RgbaImage, NetError> {
    image::load_from_memory(bytes).map(|image| image.to_rgba8()).map_err(|_| NetError::BadBody)
}

impl Link {
    pub fn tracks(&self) -> Result<Vec<Track>, NetError> {
        #[derive(Deserialize)]
        struct Tracks {
            tracks: Vec<Track>,
        }
        self.get_kept_json::<Tracks>("/tracks").map(|answer| answer.tracks)
    }

    pub fn track_info(&self, file_name: &str) -> Result<TrackInfo, NetError> {
        #[derive(Deserialize)]
        struct Info {
            info: Vec<TrackInfo>,
        }
        let answer: Info = self.get_kept_json(&format!("/trackInfo/{file_name}"))?;
        answer.info.into_iter().next().ok_or(NetError::BadBody)
    }

    pub fn records_of(&self, nickname: &str) -> Result<Records, NetError> {
        #[derive(Deserialize)]
        struct Row {
            #[serde(deserialize_with = "number")]
            difficulty: f64,
            #[serde(flatten)]
            record: Record,
        }
        #[derive(Deserialize)]
        struct Answer {
            records: HashMap<String, Vec<Row>>,
        }
        let answer: Answer = self.get_kept_json(&format!("/trackRecords/{}", encode(nickname)))?;
        let sorted = answer.records.into_iter().map(|(file, rows)| {
            let mut records: [Option<Record>; 3] = Default::default();
            for row in rows {
                if let Some(slot) = records.get_mut((row.difficulty as usize).wrapping_sub(1)) {
                    *slot = Some(row.record);
                }
            }
            (file, records)
        });
        Ok(sorted.collect())
    }

    /// `difficulty` counts from 0. Without a nickname the place is 0.
    pub fn board(&self, file_name: &str, difficulty: usize, nickname: Option<&str>) -> Result<Board, NetError> {
        let name = encode(nickname.unwrap_or("guest"));
        let board: Board = self.get_json(&format!("/records/{file_name}/{}/record/DESC/{name}", difficulty + 1))?;
        Ok(if nickname.is_some() { board } else { Board { rank: 0.0, ..board } })
    }

    pub fn ranking(&self) -> Result<Vec<Ranked>, NetError> {
        self.get_json::<Results<Ranked>>("/ranking/DESC/50").map(|answer| answer.results)
    }

    pub fn user(&self) -> Result<User, NetError> {
        #[derive(Deserialize)]
        struct Answer {
            user: User,
        }
        self.get_json::<Answer>("/user").map(|answer| answer.user)
    }

    pub fn profile(&self, nickname: &str) -> Result<Profile, NetError> {
        #[derive(Deserialize)]
        struct Answer {
            user: Profile,
            #[serde(default, deserialize_with = "number")]
            rank: f64,
        }
        let answer: Answer = self.get_json(&format!("/profile/nickname/{}", encode(nickname)))?;
        Ok(Profile { rank: answer.rank, ..answer.user })
    }

    pub fn recent_plays(&self, nickname: &str) -> Result<Vec<Played>, NetError> {
        let path = format!("/recentPlays/nickname/{}", encode(nickname));
        let rows = self.get_json::<Results<Option<Played>>>(&path)?.results;
        Ok(rows.into_iter().flatten().collect())
    }

    pub fn best_plays(&self, nickname: &str) -> Result<Vec<Played>, NetError> {
        self.get_json::<Results<Played>>(&format!("/bestRecords/{}", encode(nickname))).map(|answer| answer.results)
    }

    pub fn notice(&self, language: &str) -> Result<Notice, NetError> {
        #[derive(Deserialize)]
        struct Answer {
            data: Vec<Notice>,
        }
        let answer: Answer = self.get_json(&format!("/notices/{language}?limit=1"))?;
        answer.data.into_iter().next().ok_or(NetError::Status(404))
    }

    pub fn team_profile(&self, name: &str) -> Result<Vec<TeamEntry>, NetError> {
        #[derive(Deserialize)]
        struct Answer {
            #[serde(deserialize_with = "list")]
            data: Vec<TeamEntry>,
        }
        self.get_kept_json::<Answer>(&format!("/teamProfile/{}", encode(name))).map(|answer| answer.data)
    }

    /* ---- Pictures ---------------------------------------------------------------- */

    pub fn album(&self, file_name: &str, resolution: u32) -> Result<RgbaImage, NetError> {
        decode(&self.file(&format!("/albums/{resolution}/{file_name}.webp"), Freshness::Days(30))?)
    }

    pub fn banner(&self, name: &str) -> Result<RgbaImage, NetError> {
        decode(&self.file(&format!("/banners/{}.webp", encode(name)), Freshness::Days(30))?)
    }

    pub fn picture(&self, url: &str) -> Result<RgbaImage, NetError> {
        decode(&self.fetch(url, Freshness::Days(1))?)
    }

    /// Profile picture of a player, by nickname.
    pub fn picture_of(&self, nickname: &str) -> Result<RgbaImage, NetError> {
        #[derive(Deserialize)]
        struct Answer {
            picture: Option<String>,
        }
        let answer: Answer = self.get_kept_json(&format!("/profilePic/{}", encode(nickname)))?;
        self.picture(&answer.picture.ok_or(NetError::Status(404))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tracks() {
        let text =
            r#"{"name":"A","fileName":"a","producer":"P","bpm":130,"difficulty":"[1,0,12]","originalName":"가"}"#;
        let track: Track = serde_json::from_str(text).unwrap();
        assert_eq!(track.difficulty, [1, 0, 12]);
        assert_eq!((track.title(true), track.title(false)), ("가", "A"));
    }
    #[test]
    fn reads_numbers_in_strings() {
        let text = r#"{"bpm":127,"bullet_density":"[0,17,34]","note_density":[0,18,57],"speed":"[0,1.5,2.5]"}"#;
        let info: TrackInfo = serde_json::from_str(text).unwrap();
        assert_eq!((info.bullet_density, info.speed), ([0.0, 17.0, 34.0], [0.0, 1.5, 2.5]));
        let text = r#"{"nickname":"a","rating":"6921","scoreSum":"9259717857","1stNum":9,"ownedAlias":"[0,3]"}"#;
        let profile: Profile = serde_json::from_str(text).unwrap();
        assert_eq!((profile.rating, profile.score_sum, profile.firsts), (6921.0, 9_259_717_857.0, 9.0));
        assert_eq!(profile.owned_alias, [0, 3]);
    }
}
