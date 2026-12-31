//! Machine time in ms since the program started.

use std::sync::OnceLock;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

struct Origin {
    ticks: i64,
    per_ms: f64,
}

fn origin() -> &'static Origin {
    static ORIGIN: OnceLock<Origin> = OnceLock::new();
    ORIGIN.get_or_init(|| {
        let mut frequency = 0;
        // SAFETY: the out pointer is valid.
        let _ = unsafe { QueryPerformanceFrequency(&mut frequency) };
        Origin { ticks: ticks(), per_ms: frequency.max(1) as f64 / 1000.0 }
    })
}

fn ticks() -> i64 {
    let mut ticks = 0;
    // SAFETY: the out pointer is valid.
    let _ = unsafe { QueryPerformanceCounter(&mut ticks) };
    ticks
}

pub fn now_ms() -> f64 {
    let origin = origin();
    (ticks() - origin.ticks) as f64 / origin.per_ms
}

/// Counter value in ms at which `now_ms` is 0.
pub fn origin_ms() -> f64 {
    let origin = origin();
    origin.ticks as f64 / origin.per_ms
}
