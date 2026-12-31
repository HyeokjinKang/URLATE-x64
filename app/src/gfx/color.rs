//! Straight-alpha sRGB colors.

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

pub const WHITE: Color = Color::rgb(0xFF_FFFF);
pub const BLACK: Color = Color::rgb(0x00_0000);

impl Color {
    pub const fn rgb(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xFF) as f32 / 255.0,
            g: ((hex >> 8) & 0xFF) as f32 / 255.0,
            b: (hex & 0xFF) as f32 / 255.0,
            a: 1.0,
        }
    }

    pub const fn gray(level: u8) -> Self {
        let level = level as f32 / 255.0;
        Self { r: level, g: level, b: level, a: 1.0 }
    }

    /// Parse `#RGB`, `#RRGGBB` or `#RRGGBBAA`.
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.trim().strip_prefix('#')?;
        let value = u32::from_str_radix(hex, 16).ok()?;
        match hex.len() {
            3 => {
                let wide = |shift: u32| ((value >> shift) & 0xF) * 0x11;
                Some(Self::rgb((wide(8) << 16) | (wide(4) << 8) | wide(0)))
            }
            6 => Some(Self::rgb(value)),
            8 => Some(Self::rgb(value >> 8).alpha((value & 0xFF) as f32 / 255.0)),
            _ => None,
        }
    }

    /// The same color with another alpha.
    pub const fn alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    pub fn fade(self, by: f32) -> Self {
        Self { a: self.a * by, ..self }
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        Self {
            r: lerp(self.r, other.r),
            g: lerp(self.g, other.g),
            b: lerp(self.b, other.b),
            a: lerp(self.a, other.a),
        }
    }

    pub fn array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    pub fn bytes(self) -> [u8; 4] {
        self.array().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
    }
}
