//! Colors of the notes, bullets, judgements and the cursor.

use crate::gfx::{Color, Paint, WHITE};
use serde_json::Value;
use urlate_core::rules::Judge;

pub const DIFFICULTIES: [Color; 3] = [Color::rgb(0x31A97E), Color::rgb(0xF0C21D), Color::rgb(0xFF774B)];
pub const TUTORIAL: Color = Color::rgb(0x6021FF);

#[derive(Debug, Clone)]
pub enum Fill {
    Solid(Color),
    Gradient(Vec<(f32, Color)>),
}

impl Fill {
    fn parse(value: &Value) -> Option<Self> {
        let Some(stops) = value.get("stops").and_then(Value::as_array) else {
            return Some(Self::Solid(Color::parse(value.get("color")?.as_str()?)?));
        };
        let stops: Vec<_> = stops
            .iter()
            .filter_map(|stop| {
                let at = stop.get("percentage")?.as_f64()? as f32 / 100.0;
                Some((at, Color::parse(stop.get("color")?.as_str()?)?))
            })
            .collect();
        (!stops.is_empty()).then_some(Self::Gradient(stops))
    }

    /// Diagonal of a square of `size` around the origin.
    pub fn paint(&self, size: f32) -> Paint {
        match self {
            Self::Solid(color) => Paint::Solid(*color),
            Self::Gradient(stops) => Paint::Linear([-size, -size, size, size], stops.clone()),
        }
    }

    pub fn first(&self) -> Color {
        match self {
            Self::Solid(color) => *color,
            Self::Gradient(stops) => stops.first().map_or(WHITE, |stop| stop.1),
        }
    }

    pub fn last(&self) -> Color {
        match self {
            Self::Solid(color) => *color,
            Self::Gradient(stops) => stops.last().map_or(WHITE, |stop| stop.1),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Stroke {
    pub fill: Fill,
    /// In thousandths of the screen width
    pub width: f32,
}

impl Stroke {
    fn parse(value: Option<&Value>) -> Option<Self> {
        let value = value?;
        Some(Self { fill: Fill::parse(value)?, width: value.get("width")?.as_f64()? as f32 })
    }
}

#[derive(Debug, Clone)]
pub struct NoteSkin {
    pub fill: Fill,
    pub indicator: Stroke,
    pub outline: Option<Stroke>,
}

#[derive(Debug, Clone)]
pub struct Shape {
    pub fill: Fill,
    pub outline: Option<Stroke>,
}

impl Shape {
    fn parse(value: Option<&Value>) -> Option<Self> {
        let value = value?;
        Some(Self { fill: Fill::parse(value)?, outline: Stroke::parse(value.get("outline")) })
    }
}

#[derive(Debug, Clone)]
pub struct Skin {
    pub notes: [NoteSkin; 3],
    pub bullet: Shape,
    pub cursor: Shape,
    judges: [Fill; 5],
}

const JUDGES: [&str; 5] = ["perfect", "great", "good", "bad", "miss"];

impl Default for Skin {
    fn default() -> Self {
        let solid = |hex| Fill::Solid(Color::rgb(hex));
        let note = |fill, indicator, outline: Option<u32>| NoteSkin {
            fill: solid(fill),
            indicator: Stroke { fill: solid(indicator), width: 3.5 },
            outline: outline.map(|hex| Stroke { fill: solid(hex), width: 3.0 }),
        };
        let gradient = |from, to| Fill::Gradient(vec![(0.0, Color::rgb(from)), (1.0, Color::rgb(to))]);
        Self {
            notes: [
                note(0xD0B060, 0xD0B060, Some(0x927B44)),
                note(0xBFA6D9, 0xBFA6D9, Some(0x9476B5)),
                note(0xE7877A, 0xBF685C, None),
            ],
            bullet: Shape { fill: Fill::Solid(WHITE), outline: None },
            cursor: Shape {
                fill: Fill::Solid(WHITE),
                outline: Some(Stroke { fill: gradient(0x43DDA6, 0x35B789), width: 3.0 }),
            },
            judges: [gradient(0x90F482, 0x73AADD), solid(0x73DFD2), solid(0xCCE97C), solid(0xEDC77D), solid(0xF96C5A)],
        }
    }
}

impl Skin {
    pub fn parse(value: &Value) -> Option<Self> {
        let default = Self::default();
        let note = |i: usize| {
            let value = value.get("note")?.get(i)?;
            Some(NoteSkin {
                fill: Fill::parse(value)?,
                indicator: Stroke::parse(value.get("indicator"))?,
                outline: Stroke::parse(value.get("outline")),
            })
        };
        let tap = note(0)?;
        let judges = value.get("judges");
        Some(Self {
            notes: [tap.clone(), note(1).unwrap_or_else(|| tap.clone()), note(2).unwrap_or(tap)],
            bullet: Shape::parse(value.get("bullet"))?,
            cursor: Shape::parse(value.get("cursor"))?,
            judges: std::array::from_fn(|i| {
                judges.and_then(|j| Fill::parse(j.get(JUDGES[i])?)).unwrap_or_else(|| default.judges[i].clone())
            }),
        })
    }

    /// Judgement colors of the skin, or the usual ones when the player turned them off.
    pub fn with_judges(mut self, is_applied: bool) -> Self {
        if !is_applied {
            self.judges = Self::default().judges;
        }
        self
    }

    pub fn judge(&self, judge: Judge) -> &Fill {
        &self.judges[match judge {
            Judge::Perfect => 0,
            Judge::Great => 1,
            Judge::Good => 2,
            Judge::Bad => 3,
            Judge::Miss => 4,
        }]
    }
}
