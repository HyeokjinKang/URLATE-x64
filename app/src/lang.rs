//! Texts of the interface, shared with the web pages.

use crate::platform::clock;
use std::collections::HashMap;
use windows::Win32::Globalization::GetUserDefaultUILanguage;

const LANG_KOREAN: u16 = 0x12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Korean,
    English,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::Korean => "ko",
            Self::English => "en",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "ko" => Some(Self::Korean),
            "en" => Some(Self::English),
            _ => None,
        }
    }

    pub fn of_system() -> Self {
        // SAFETY: plain query. The low ten bits are the primary language.
        let id = unsafe { GetUserDefaultUILanguage() } & 0x3FF;
        if id == LANG_KOREAN { Self::Korean } else { Self::English }
    }
}

pub struct Lang {
    pub language: Language,
    texts: HashMap<String, String>,
}

impl Lang {
    pub fn new(language: Language) -> Self {
        let sources = match language {
            Language::Korean => {
                [include_str!("../assets/locales/web/ko.json"), include_str!("../assets/locales/ko.json")]
            }
            Language::English => {
                [include_str!("../assets/locales/web/en.json"), include_str!("../assets/locales/en.json")]
            }
        };
        let mut texts = HashMap::new();
        for source in sources {
            let parsed: HashMap<String, String> = serde_json::from_str(source).unwrap_or_default();
            texts.extend(parsed);
        }
        Self { language, texts }
    }

    /// Text of a key, or the key itself when it is missing.
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.texts.get(key).map_or(key, String::as_str)
    }

    /// Day of a time of the server.
    pub fn date(&self, iso: &str) -> String {
        match clock::local_date(iso) {
            Some([year, month, day]) if self.is_korean() => format!("{year}. {month}. {day}."),
            Some([year, month, day]) => format!("{month}/{day}/{year}"),
            None => "-".into(),
        }
    }

    pub fn is_korean(&self) -> bool {
        self.language == Language::Korean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_have_the_same_keys() {
        let (ko, en) = (Lang::new(Language::Korean), Lang::new(Language::English));
        let missing: Vec<_> = ko
            .texts
            .keys()
            .filter(|k| !en.texts.contains_key(*k))
            .chain(en.texts.keys().filter(|k| !ko.texts.contains_key(*k)))
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
        assert_eq!(ko.get("lang"), "ko");
    }
}
