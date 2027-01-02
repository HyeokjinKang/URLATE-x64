//! Images that upload themselves when they are first drawn, and again after the device was lost.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub(super) struct Upload {
    pub device: u64,
    pub view: ID3D11ShaderResourceView,
}

pub struct Texture {
    pub id: u64,
    width: u32,
    height: u32,
    /// Premultiplied RGBA
    pub(super) pixels: Vec<u8>,
    pub(super) upload: RefCell<Option<Upload>>,
}

// SAFETY: `upload` is only touched by the thread that draws, which owns the device.
unsafe impl Send for Texture {}
// SAFETY: see above
unsafe impl Sync for Texture {}

impl std::fmt::Debug for Texture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Texture({}, {}x{})", self.id, self.width, self.height)
    }
}

impl Texture {
    pub fn from_premultiplied(width: u32, height: u32, pixels: Vec<u8>) -> Self {
        debug_assert_eq!(pixels.len(), (width * height * 4) as usize);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        Self { id, width, height, pixels, upload: RefCell::new(None) }
    }

    pub fn from_straight(image: image::RgbaImage) -> Self {
        let (width, height) = image.dimensions();
        let mut pixels = image.into_raw();
        for px in pixels.chunks_exact_mut(4) {
            let a = u16::from(px[3]);
            for channel in &mut px[..3] {
                *channel = ((u16::from(*channel) * a + 127) / 255) as u8;
            }
        }
        Self::from_premultiplied(width, height, pixels)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, image::ImageError> {
        Ok(Self::from_straight(image::load_from_memory(bytes)?.into_rgba8()))
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Width over height
    pub fn ratio(&self) -> f32 {
        self.width as f32 / self.height as f32
    }

    #[cfg(test)]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    #[cfg(test)]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * self.width + x) * 4) as usize;
        std::array::from_fn(|i| self.pixels[at + i])
    }
}
