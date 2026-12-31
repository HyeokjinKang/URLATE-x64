//! Blurred pictures behind the screens.

use crate::gfx::Texture;
use image::RgbaImage;
use image::imageops::{FilterType, resize};

/// Width the blur radii are given for
const REFERENCE_WIDTH: f32 = 1920.0;
const WORK_WIDTH: u32 = 640;

#[derive(Debug, Clone, Copy)]
pub struct Look {
    /// CSS blur radius on a screen 1920 px wide
    pub blur: f32,
    pub saturation: f32,
    pub brightness: f32,
}

pub fn blurred(image: &RgbaImage, look: Look) -> Texture {
    let height = (WORK_WIDTH * image.height()).div_ceil(image.width().max(1)).max(1);
    let small = resize(image, WORK_WIDTH, height, FilterType::Triangle);
    let mut pixels: Vec<[f32; 3]> = small.pixels().map(|p| [p[0], p[1], p[2]].map(f32::from)).collect();
    let sigma = look.blur * WORK_WIDTH as f32 / REFERENCE_WIDTH;
    for radius in box_radii(sigma) {
        pixels = pass(&pixels, WORK_WIDTH as usize, radius);
        pixels = pass(&pixels, height as usize, radius);
    }
    let bytes = pixels
        .iter()
        .flat_map(|p| {
            let gray = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
            let [r, g, b] =
                p.map(|v| ((gray + (v - gray) * look.saturation) * look.brightness).round().clamp(0.0, 255.0) as u8);
            [r, g, b, 255]
        })
        .collect();
    Texture::from_premultiplied(WORK_WIDTH, height, bytes)
}

/// Radii of three box blurs that together come close to a gaussian.
fn box_radii(sigma: f32) -> [usize; 3] {
    let ideal = (12.0 * sigma * sigma / 3.0 + 1.0).sqrt();
    let mut low = ideal.floor() as i32;
    if low % 2 == 0 {
        low -= 1;
    }
    let low = low.max(1);
    let l = low as f32;
    let small = ((12.0 * sigma * sigma - 3.0 * l * l - 12.0 * l - 9.0) / (-4.0 * l - 4.0)).round();
    std::array::from_fn(|i| if (i as f32) < small { low / 2 } else { low / 2 + 1 }).map(|r| r.max(0) as usize)
}

/// Blur along the rows and transpose, so that two passes cover both directions.
fn pass(input: &[[f32; 3]], width: usize, radius: usize) -> Vec<[f32; 3]> {
    let height = input.len() / width;
    let mut out = vec![[0.0; 3]; input.len()];
    let scale = 1.0 / (2 * radius + 1) as f32;
    for (y, row) in input.chunks_exact(width).enumerate() {
        let at = |x: isize| row[x.clamp(0, width as isize - 1) as usize];
        let r = radius as isize;
        let mut sum = [0.0_f32; 3];
        for x in -r..=r {
            let pixel = at(x);
            (0..3).for_each(|c| sum[c] += pixel[c]);
        }
        for x in 0..width {
            out[x * height + y] = sum.map(|v| v * scale);
            let (leaving, entering) = (at(x as isize - r), at(x as isize + r + 1));
            (0..3).for_each(|c| sum[c] += entering[c] - leaving[c]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_match_the_gaussian() {
        for sigma in [1.0_f32, 3.3, 10.0] {
            let variance: f32 =
                box_radii(sigma).iter().map(|r| ((2 * r + 1) as f32).powi(2) - 1.0).sum::<f32>() / 12.0;
            assert!((variance.sqrt() - sigma).abs() < 0.35, "{sigma} {}", variance.sqrt());
        }
    }

    #[test]
    fn keeps_a_flat_picture_flat() {
        let image = RgbaImage::from_pixel(64, 32, image::Rgba([100, 50, 200, 255]));
        let look = Look { blur: 10.0, saturation: 1.0, brightness: 0.5 };
        let texture = blurred(&image, look);
        assert_eq!((texture.width(), texture.height()), (640, 320));
        assert_eq!(texture.pixel(300, 200), [50, 25, 100, 255]);
    }
}
