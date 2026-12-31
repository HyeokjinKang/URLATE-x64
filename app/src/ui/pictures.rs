//! Pictures from the network, kept for as long as they are shown.

use super::backdrop::{Look, blurred};
use crate::gfx::Texture;
use crate::net::client::{Client, Task};
use std::collections::HashMap;
use std::sync::Arc;

const ALBUM_LIMIT: usize = 24;
const LIMIT: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Picture {
    Album { file: String, resolution: u32 },
    Banner(String),
    Address(String),
}

/// Look of a blurred picture in thousandths
type LookKey = (u32, u32, u32);

struct Entry {
    task: Task<Option<Arc<Texture>>>,
    used: u64,
}

#[derive(Default)]
pub struct Pictures {
    entries: HashMap<(Picture, Option<LookKey>), Entry>,
    clock: u64,
}

impl Pictures {
    pub fn get(&mut self, client: &Client, picture: &Picture) -> Option<Arc<Texture>> {
        self.find(client, picture, None)
    }

    pub fn blurred(&mut self, client: &Client, picture: &Picture, look: Look) -> Option<Arc<Texture>> {
        self.find(client, picture, Some(look))
    }

    /// Whether the picture has arrived or will not come.
    pub fn is_settled(&self, picture: &Picture) -> bool {
        self.entries.get(&(picture.clone(), None)).is_some_and(|entry| !entry.task.is_running())
    }

    fn find(&mut self, client: &Client, picture: &Picture, look: Option<Look>) -> Option<Arc<Texture>> {
        self.clock += 1;
        let look_key = look.map(|look| {
            let round = |value: f32| (value * 1000.0) as u32;
            (round(look.blur), round(look.saturation), round(look.brightness))
        });
        let key = (picture.clone(), look_key);
        if !self.entries.contains_key(&key) {
            self.trim(matches!(picture, Picture::Album { .. }));
            let source = picture.clone();
            let task = client.run(move |link| {
                let image = match &source {
                    Picture::Album { file, resolution } => link.album(file, *resolution),
                    Picture::Banner(name) => link.banner(name),
                    Picture::Address(url) => link.picture(url),
                };
                let image = image.ok()?;
                Some(Arc::new(match look {
                    Some(look) => blurred(&image, look),
                    None => Texture::from_straight(image),
                }))
            });
            self.entries.insert(key.clone(), Entry { task, used: 0 });
        }
        let entry = self.entries.get_mut(&key)?;
        entry.used = self.clock;
        entry.task.poll()?.clone()
    }

    /// Make room for one more of the same kind.
    fn trim(&mut self, is_album: bool) {
        let limit = if is_album { ALBUM_LIMIT } else { LIMIT };
        let mut kept: Vec<_> = self
            .entries
            .iter()
            .filter(|((picture, _), _)| matches!(picture, Picture::Album { .. }) == is_album)
            .map(|(key, entry)| (entry.used, key.clone()))
            .collect();
        if kept.len() < limit {
            return;
        }
        kept.sort_unstable_by_key(|(used, _)| *used);
        for (_, key) in kept.drain(..=kept.len() - limit) {
            self.entries.remove(&key);
        }
    }
}
