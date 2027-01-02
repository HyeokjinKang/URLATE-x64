//! Letters of the ranks: two halves that make a letter, and the cuts through it.

use super::art::render;
use crate::gfx::{Color, Texture};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use urlate_core::rules::Rank;

const FILES: [&str; 6] = [
    include_str!("../../assets/images/ranks/ss.svg"),
    include_str!("../../assets/images/ranks/s.svg"),
    include_str!("../../assets/images/ranks/a.svg"),
    include_str!("../../assets/images/ranks/b.svg"),
    include_str!("../../assets/images/ranks/c.svg"),
    include_str!("../../assets/images/ranks/f.svg"),
];
const CUT: &str = "class=\"rankCut\" fill=\"none\"";

/// What is drawn of a letter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Upper,
    Lower,
    /// The whole letter with its first cuts
    Cut(usize),
}

/// Measures of a letter in the units of its file.
pub struct Shape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Lines along the cuts, from the lower left
    pub trails: Vec<[f32; 4]>,
}

static SHAPES: LazyLock<Vec<Shape>> = LazyLock::new(|| FILES.iter().map(|file| Shape::read(file)).collect());

impl Shape {
    pub fn of(rank: Rank) -> &'static Self {
        &SHAPES[rank as usize]
    }

    fn read(file: &str) -> Self {
        let number = |tag: &str, name: &str| {
            let value = tag.split_once(&format!(" {name}=\"")).and_then(|(_, rest)| rest.split('"').next());
            value.and_then(|value| value.parse().ok()).unwrap_or(0.0)
        };
        let view = file.split_once("viewBox=\"").and_then(|(_, rest)| rest.split('"').next()).unwrap_or_default();
        let mut view = view.split(' ').map(|value| value.parse().unwrap_or(1.0));
        let mut next = || view.next().unwrap_or(1.0);
        let lines = file.split("<line ").skip(1).filter_map(|rest| rest.split('>').next());
        Self {
            x: next(),
            y: next(),
            w: next(),
            h: next(),
            trails: lines.map(|tag| ["x1", "y1", "x2", "y2"].map(|name| number(tag, name))).collect(),
        }
    }

    pub fn ratio(&self) -> f32 {
        self.w / self.h
    }
}

pub fn color(rank: Rank) -> Color {
    match rank {
        Rank::SS => Color::rgb(0x77B5F4),
        Rank::S => Color::rgb(0xFAEB1F),
        Rank::A => Color::rgb(0x42E24F),
        Rank::B => Color::rgb(0x22C7F0),
        Rank::C => Color::rgb(0xF14B66),
        Rank::F => Color::rgb(0xC0C0C0),
    }
}

/// Letters at the sizes they are shown in.
#[derive(Default)]
pub struct Letters(HashMap<(u8, Part, u32), Option<Arc<Texture>>>);

impl Letters {
    pub fn get(&mut self, rank: Rank, part: Part, height: f32) -> Option<Arc<Texture>> {
        let size = height.round().clamp(1.0, 2048.0) as u32;
        let letter = self.0.entry((rank as u8, part, size));
        letter.or_insert_with(|| render(edit(FILES[rank as usize], part).as_bytes(), size, false).map(Arc::new)).clone()
    }
}

fn edit(file: &str, part: Part) -> String {
    match part {
        Part::Upper => file.replace("class=\"rankLower\"", "display=\"none\""),
        Part::Lower => file.replace("class=\"rankUpper\"", "display=\"none\""),
        Part::Cut(count) => file.replacen(CUT, "fill=\"#000\"", count),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RANKS: [Rank; 6] = [Rank::SS, Rank::S, Rank::A, Rank::B, Rank::C, Rank::F];

    #[test]
    fn every_letter_has_its_cuts() {
        for (rank, cuts) in RANKS.into_iter().zip([0, 0, 1, 2, 3, 4]) {
            let shape = Shape::of(rank);
            assert_eq!(shape.trails.len(), cuts);
            assert_eq!(FILES[rank as usize].matches(CUT).count(), cuts);
            assert!(shape.trails.iter().all(|[x1, y1, x2, y2]| x1 < x2 && y1 > y2));
            assert_eq!(shape.h, 750.0);
        }
    }

    #[test]
    fn halves_and_cuts_take_something_away() {
        let ink = |rank: Rank, part| {
            let letter = render(edit(FILES[rank as usize], part).as_bytes(), 75, false).unwrap();
            letter.pixels().iter().skip(3).step_by(4).map(|alpha| u64::from(*alpha)).sum::<u64>()
        };
        for rank in RANKS {
            let whole = ink(rank, Part::Cut(0));
            assert!(ink(rank, Part::Upper) < whole && ink(rank, Part::Lower) < whole);
            for cut in 1..=Shape::of(rank).trails.len() {
                assert!(ink(rank, Part::Cut(cut)) < ink(rank, Part::Cut(cut - 1)));
            }
        }
    }
}
