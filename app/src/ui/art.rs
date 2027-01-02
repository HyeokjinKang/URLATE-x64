//! Pictures shipped with the game: images decoded in the background and icons drawn at the size they are shown.

use super::rank::{Letters, Part};
use crate::gfx::Texture;
use resvg::{tiny_skia, usvg};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use urlate_core::rules::Rank;

macro_rules! images {
    ($($name:literal),* $(,)?) => {
        const IMAGES: &[(&str, &[u8])] =
            &[$(($name, include_bytes!(concat!("../../assets/images/", $name, ".webp")))),*];
    };
}

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] =
            &[$(($name, include_bytes!(concat!("../../assets/images/icons/", $name, ".svg")))),*,
              ("supporters", include_bytes!("../../assets/images/credits/supporters.svg"))];
    };
}

images![
    "backgrounds/main",
    "backgrounds/decorations",
    "backgrounds/decorations-option",
    "backgrounds/decorations-advanced",
    "backgrounds/loading",
    "backgrounds/editor",
    "brand/asio-compatible",
    "brand/logo-lite-mark",
    "brand/logo-transparent",
    "ui/tracks",
    "icons/note",
    "profile/user",
    "nav/play",
    "nav/play-active",
    "nav/editor",
    "nav/editor-active",
    "nav/rank",
    "nav/rank-active",
    "credits/alkmerlin",
    "credits/altari",
    "credits/coupy",
    "credits/geoplex",
    "credits/greenstar",
    "credits/hanukoon",
    "credits/kiwiyou",
    "credits/ranol",
    "credits/sihyeon",
];

icons![
    "ap",
    "arrow-down-right-circle",
    "at-sign",
    "auto",
    "clear",
    "copy",
    "cursor-pointer",
    "design-pencil",
    "edit-pencil-solid",
    "eye",
    "eye-closed",
    "fc",
    "floppy-disk-solid",
    "github",
    "help-circle",
    "info-circle",
    "instagram",
    "magnet-solid",
    "medal",
    "medal-solid",
    "metronome",
    "minus",
    "nav-arrow-down",
    "nav-arrow-down-solid",
    "nav-arrow-left",
    "next",
    "one-point-circle",
    "orthogonal-view",
    "paste-clipboard",
    "pause-solid",
    "play-auto",
    "play-solid",
    "plus",
    "plus-circle-solid",
    "power",
    "question-mark",
    "quote",
    "rate",
    "recent",
    "resize",
    "retry",
    "settings",
    "sidebar-collapse",
    "sidebar-expand",
    "soundcloud",
    "star",
    "stop-solid",
    "telegram-circle",
    "web",
    "x",
    "xmark-circle-000000",
    "youtube",
    "zoom-in",
    "zoom-out",
];

const DECODERS: usize = 4;

pub struct Art {
    images: HashMap<&'static str, Arc<Texture>>,
    incoming: Receiver<(&'static str, Texture)>,
    icons: HashMap<(&'static str, u32, bool), Arc<Texture>>,
    letters: Letters,
    blank: Arc<Texture>,
}

impl Art {
    pub fn new() -> Self {
        let (sender, incoming) = channel();
        let queue = Arc::new(Mutex::new(IMAGES.iter()));
        for _ in 0..DECODERS {
            let (sender, queue) = (sender.clone(), queue.clone());
            std::thread::spawn(move || {
                loop {
                    let next = queue.lock().ok().and_then(|mut queue| queue.next());
                    let Some((name, bytes)) = next else { return };
                    if let Ok(texture) = Texture::decode(bytes) {
                        let _ = sender.send((*name, texture));
                    }
                }
            });
        }
        Self {
            images: HashMap::new(),
            incoming,
            icons: HashMap::new(),
            letters: Letters::default(),
            blank: Arc::new(Texture::from_premultiplied(1, 1, vec![0; 4])),
        }
    }

    pub fn is_ready(&mut self) -> bool {
        self.update();
        self.images.len() == IMAGES.len()
    }

    fn update(&mut self) {
        for (name, texture) in self.incoming.try_iter() {
            self.images.insert(name, Arc::new(texture));
        }
    }

    /// An image, or a transparent one while it is being decoded.
    pub fn image(&mut self, name: &str) -> Arc<Texture> {
        if !self.images.contains_key(name) {
            self.update();
        }
        self.images.get(name).unwrap_or(&self.blank).clone()
    }

    /// An icon as a white shape that is tinted when drawn.
    pub fn icon(&mut self, name: &'static str, height: f32) -> Arc<Texture> {
        self.svg(name, height, true)
    }

    /// An icon in its own colors.
    pub fn colored(&mut self, name: &'static str, height: f32) -> Arc<Texture> {
        self.svg(name, height, false)
    }

    /// The letter of a rank, or a part of it.
    pub fn letter(&mut self, rank: Rank, part: Part, height: f32) -> Arc<Texture> {
        self.letters.get(rank, part, height).unwrap_or_else(|| self.blank.clone())
    }

    fn svg(&mut self, name: &'static str, height: f32, is_mask: bool) -> Arc<Texture> {
        let size = height.round().clamp(1.0, 1024.0) as u32;
        if let Some(icon) = self.icons.get(&(name, size, is_mask)) {
            return icon.clone();
        }
        let bytes = ICONS.iter().find(|(icon, _)| *icon == name).map(|(_, bytes)| *bytes);
        let icon = bytes.and_then(|bytes| render(bytes, size, is_mask)).map_or(self.blank.clone(), Arc::new);
        self.icons.insert((name, size, is_mask), icon.clone());
        icon
    }
}

/// Draw a picture that is too large to wait for.
pub fn draw_large(name: &str, height: u32) -> Option<Texture> {
    let (_, bytes) = ICONS.iter().find(|(icon, _)| *icon == name)?;
    render(bytes, height, false)
}

pub(super) fn render(svg: &[u8], height: u32, is_mask: bool) -> Option<Texture> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let scale = height as f32 / tree.size().height();
    let width = (tree.size().width() * scale).ceil().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let mut pixels = pixmap.take();
    if is_mask {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            *pixel = [pixel[3]; 4];
        }
    }
    Some(Texture::from_premultiplied(width, height, pixels))
}
