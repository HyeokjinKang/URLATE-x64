//! Screens of the game.

pub mod play;

use crate::app::{Game, Screen};
use crate::net::api::Track;

pub fn first(game: &Game) -> Box<dyn Screen> {
    let var = |name: &str| std::env::var(name).ok();
    let track = Track {
        file_name: var("SONG").unwrap_or("yeah".into()),
        name: "Test".into(),
        difficulty: [1, 5, 9],
        ..Default::default()
    };
    let setup = play::Setup {
        track,
        difficulty: Some(var("DIFF").and_then(|d| d.parse().ok()).unwrap_or(0)),
        rate: 1.0,
        is_auto: var("AUTO").is_some(),
        hides_text: false,
        best_score: Some(10_000_000),
    };
    Box::new(play::PlayScreen::new(game, setup))
}

/// Where a play returns to.
pub fn home(game: &Game) -> Box<dyn Screen> {
    first(game)
}
