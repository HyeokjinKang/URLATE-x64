//! Growth of the play card into the song select, and back.

use crate::gfx::{Canvas, Rect};
use crate::ui::ease::SWIFT;

pub const OPEN_MS: f64 = 550.0;
pub const CLOSE_MS: f64 = 400.0;

/// Where the parts that both have lie on the menu.
#[derive(Debug, Clone, Copy, Default)]
pub struct Places {
    pub card: Rect,
    pub album: Rect,
    pub song: Rect,
}

#[derive(Debug, Clone, Copy)]
pub struct Morph {
    places: Places,
    /// 0 on the card, 1 on the whole screen
    at: f32,
    /// Opacity of what the card does not have
    pub parts: f32,
    pub opacity: f32,
}

fn mix(from: f32, to: f32, at: f32) -> f32 {
    from + (to - from) * at
}

impl Morph {
    pub fn open(places: Places, elapsed: f64) -> Self {
        let parts = ((elapsed / OPEN_MS) as f32 * 2.0 - 1.0).clamp(0.0, 1.0);
        Self { places, at: SWIFT.since(elapsed, 0.0, OPEN_MS), parts, opacity: 1.0 }
    }

    pub fn close(places: Places, elapsed: f64) -> Self {
        let passed = (elapsed / CLOSE_MS).clamp(0.0, 1.0) as f32 * 2.0;
        Self {
            places,
            at: 1.0 - SWIFT.since(elapsed, 0.0, CLOSE_MS),
            parts: (1.0 - passed).max(0.0),
            opacity: (2.0 - passed).min(1.0),
        }
    }

    /// Keep what follows inside the card.
    pub fn cut(&self, canvas: &mut Canvas, screen: Rect, radius: f32) {
        let card = self.places.card;
        let (x, y) = (mix(card.x, screen.x, self.at), mix(card.y, screen.y, self.at));
        let (right, bottom) =
            (mix(card.right(), screen.right(), self.at), mix(card.bottom(), screen.bottom(), self.at));
        canvas.mask(Rect::new(x, y, right - x, bottom - y), radius * (1.0 - self.at));
    }

    /// Bring the album from the card to `to`.
    pub fn carry_album(&self, canvas: &mut Canvas, to: Rect) {
        self.carry(canvas, self.places.album, to);
    }

    /// The same for the title and the artist.
    pub fn carry_song(&self, canvas: &mut Canvas, to: Rect) {
        self.carry(canvas, self.places.song, to);
    }

    fn carry(&self, canvas: &mut Canvas, from: Rect, to: Rect) {
        if from.w <= 0.0 || to.h <= 0.0 {
            return;
        }
        let scale = mix(from.h / to.h, 1.0, self.at);
        canvas.translate(mix(from.x, to.x, self.at), mix(from.y, to.y, self.at));
        canvas.scale(scale, scale);
        canvas.translate(-to.x, -to.y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carries_from_the_card_to_the_screen() {
        let album = Rect::new(600.0, 300.0, 200.0, 200.0);
        let places = Places { album, ..Default::default() };
        let to = Rect::new(100.0, 50.0, 400.0, 400.0);
        let place = |morph: Morph| {
            let mut canvas = Canvas::default();
            morph.carry_album(&mut canvas, to);
            let t = canvas.current_transform();
            [t.apply(to.x, to.y), t.apply(to.right(), to.bottom())]
        };
        assert_eq!(place(Morph::open(places, 0.0)), [(600.0, 300.0), (800.0, 500.0)]);
        assert_eq!(place(Morph::open(places, OPEN_MS)), [(100.0, 50.0), (500.0, 450.0)]);
        assert_eq!(place(Morph::close(places, CLOSE_MS)), [(600.0, 300.0), (800.0, 500.0)]);
    }

    #[test]
    fn hides_what_the_card_lacks_first() {
        let places = Places::default();
        assert_eq!(Morph::open(places, OPEN_MS / 2.0).parts, 0.0);
        assert_eq!(Morph::open(places, OPEN_MS).parts, 1.0);
        let half = Morph::close(places, CLOSE_MS / 2.0);
        assert_eq!((half.parts, half.opacity), (0.0, 1.0));
        assert_eq!(Morph::close(places, CLOSE_MS).opacity, 0.0);
    }
}
