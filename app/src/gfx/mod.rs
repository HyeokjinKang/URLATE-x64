//! Drawing: a canvas of anti-aliased shapes, text and images on Direct3D 11.

pub mod canvas;
pub mod color;
pub mod device;
mod dwrite;
pub mod text;
pub mod texture;

pub use canvas::{Canvas, Paint, Rect};
pub use color::{BLACK, Color, WHITE};
pub use text::{Align, Baseline, Family, Fonts, Style};
pub use texture::Texture;
