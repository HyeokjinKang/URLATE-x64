//! Options of the player. `Settings` follow the account, `Local` stay on this computer.

use crate::audio::Output;
use crate::platform::display::{Screen, ScreenMode, Size};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

pub const HIT_SOUNDS: [&str; 6] = ["default", "tick", "metal", "hihat", "clap", "blip"];

macro_rules! defaults {
    ($(#[$meta:meta])* $name:ident { $($(#[$note:meta])* $field:ident: $type:ty = $value:expr),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct $name {
            $($(#[$note])* pub $field: $type,)*
        }

        impl Default for $name {
            fn default() -> Self {
                Self { $($field: $value,)* }
            }
        }
    };
}

defaults!(General { detail_lang: String = "original".into() });
defaults!(Display { canvas_res: f64 = 100.0, album_res: u32 = 75, offset: f64 = 0.0, vsync: bool = true });
defaults!(Volume { master: f64 = 0.4, music: f64 = 1.0, hit_sound: f64 = 1.0, effect: f64 = 1.0 });
defaults!(Sound {
    volume: Volume = Volume::default(),
    offset: f64 = 0.0,
    res: String = "192kbps".into(),
    hit_sound: String = "default".into(),
});
defaults!(Input {
    sens: f64 = 1.0,
    /// 0: every key, 1: letters, 2: Z and X
    keys: i64 = 0,
    wheel_reverse: i64 = 0,
    mouse: bool = true,
    raw_input: bool = false,
});

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct HiddenJudges {
    pub perfect: bool,
    pub great: bool,
    pub good: bool,
    pub bad: bool,
    pub miss: bool,
    pub bullet: bool,
}

defaults!(Game {
    skin: String = "Default".into(),
    size: f64 = 1.0,
    judge_skin: bool = true,
    apply_judge: HiddenJudges = HiddenJudges::default(),
    counter: bool = true,
    combo_alert: bool = true,
    combo_count: u32 = 50,
});
defaults!(Editor { deny_cursor: bool = false, deny_skin: bool = false, deny_sync: bool = false });
defaults!(Settings {
    general: General = General::default(),
    display: Display = Display::default(),
    sound: Sound = Sound::default(),
    input: Input = Input::default(),
    game: Game = Game::default(),
    editor: Editor = Editor::default(),
});

impl Settings {
    pub fn parse(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        serde_json::from_value(value).ok()
    }
}

defaults!(
    /// What depends on the computer rather than on the player.
    Device {
        sound_offset: f64 = 0.0,
        sound_output: Output = Output::default(),
        display_offset: f64 = 0.0,
        vsync: bool = true,
        sens: f64 = 1.0,
        raw_input: bool = false,
        language: Option<String> = None,
        /// Was a switch that only knew two of the modes
        #[serde(alias = "isFullscreen", deserialize_with = "read_screen_mode")]
        screen_mode: ScreenMode = ScreenMode::Borderless,
        /// Resolution outside of a window, that of the desktop when it is missing
        screen_size: Option<Size> = None,
        has_seen_tutorial: bool = false,
        /// The mouse settings of the account were taken over once
        is_adopted: bool = false,
    }
);

fn read_screen_mode<'de, D: Deserializer<'de>>(source: D) -> Result<ScreenMode, D::Error> {
    Ok(match Value::deserialize(source)? {
        Value::Bool(false) => ScreenMode::Window,
        value => serde_json::from_value(value).unwrap_or(ScreenMode::Borderless),
    })
}

impl Device {
    pub fn screen(&self) -> Screen {
        Screen { mode: self.screen_mode, size: self.screen_size }
    }

    /// Where the web pages keep the same options in the settings of the account
    pub const REMOTE_FIELDS: [(&str, &str); 5] =
        [("sound", "offset"), ("display", "offset"), ("display", "vsync"), ("input", "sens"), ("input", "rawInput")];
}

defaults!(
    /// State of the song select, mirrored to the account.
    Select {
        sort: usize = 0,
        difficulty_selection: usize = 0,
        song_name: String = String::new(),
        rate: f64 = 1.0,
        disable_text: bool = false,
        auto_play: bool = false,
    }
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_format_of_the_server() {
        let server = include_str!("../tests/settings.json");
        let settings = Settings::parse(server).unwrap();
        let expected: Value = serde_json::from_str(server).unwrap();
        assert_eq!(serde_json::to_value(&settings).unwrap(), expected);
    }

    #[test]
    fn takes_over_the_switch_for_full_screen() {
        let mode = |text| serde_json::from_str::<Device>(text).unwrap().screen_mode;
        assert_eq!(mode(r#"{"isFullscreen":false}"#), ScreenMode::Window);
        assert_eq!(mode(r#"{"isFullscreen":true}"#), ScreenMode::Borderless);
        assert_eq!(mode(r#"{"screenMode":"fullscreen"}"#), ScreenMode::Fullscreen);
        assert_eq!(mode("{}"), ScreenMode::Borderless);
    }

    #[test]
    fn fills_in_missing_options() {
        let settings = Settings::parse(r#"{"sound":{"offset":12}}"#).unwrap();
        assert_eq!(settings.sound.offset, 12.0);
        assert_eq!(settings.game.combo_count, 50);
    }
}
