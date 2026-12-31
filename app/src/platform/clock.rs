//! Machine time in ms since the program started, and dates.

use std::sync::OnceLock;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;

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

pub fn year() -> u16 {
    // SAFETY: plain query.
    unsafe { GetLocalTime() }.wYear
}

/// Year, month and day on this computer of a time like `2026-11-27T07:11:48.000Z`.
pub fn local_date(iso: &str) -> Option<[u16; 3]> {
    let parts: Vec<u16> = iso.split(|c: char| !c.is_ascii_digit()).map_while(|part| part.parse().ok()).collect();
    let &[year, month, day, ref rest @ ..] = parts.as_slice() else { return None };
    let at = |i: usize| rest.get(i).copied().unwrap_or(0);
    let utc = SYSTEMTIME {
        wYear: year,
        wMonth: month,
        wDay: day,
        wHour: at(0),
        wMinute: at(1),
        wSecond: at(2),
        ..Default::default()
    };
    let mut local = SYSTEMTIME::default();
    // SAFETY: both structs live through the call.
    unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut local) }.ok()?;
    Some([local.wYear, local.wMonth, local.wDay])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_dates_of_the_server() {
        let [year, month, day] = local_date("2026-11-27T12:00:00.000Z").unwrap();
        assert_eq!((year, month), (2026, 11));
        assert!((26..=28).contains(&day));
        assert_eq!(local_date("soon"), None);
    }
}
