//! Easing curves of CSS transitions.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ease(pub f32, pub f32, pub f32, pub f32);

pub const LINEAR: Ease = Ease(0.0, 0.0, 1.0, 1.0);
pub const EASE: Ease = Ease(0.25, 0.1, 0.25, 1.0);
pub const EASE_OUT: Ease = Ease(0.0, 0.0, 0.58, 1.0);
pub const EASE_IN_OUT: Ease = Ease(0.42, 0.0, 0.58, 1.0);
/// Fast start and long tail, used by the overlays
pub const SWIFT: Ease = Ease(0.22, 1.0, 0.36, 1.0);

/// Overshoots a little
pub const POP: Ease = Ease(0.34, 1.56, 0.64, 1.0);

fn curve(a: f32, b: f32, t: f32) -> f32 {
    let u = 1.0 - t;
    3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
}

impl Ease {
    pub fn at(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        if x == 0.0 || x == 1.0 {
            return x;
        }
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..20 {
            let middle = (low + high) / 2.0;
            if curve(self.0, self.2, middle) < x {
                low = middle;
            } else {
                high = middle;
            }
        }
        curve(self.1, self.3, (low + high) / 2.0)
    }

    /// Eased progress of something that started at `start` and takes `duration`.
    pub fn since(self, now: f64, start: f64, duration: f64) -> f32 {
        if duration <= 0.0 {
            return f32::from(u8::from(now >= start));
        }
        self.at(((now - start) / duration) as f32)
    }
}
