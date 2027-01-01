//! Rows of the timeline. Elements that would overlap go to different lanes.

use crate::pattern::{
    Note, OnBeat, TRIGGER_BPM, TRIGGER_OPACITY, TRIGGER_SPEED, TRIGGER_TEXT, Trigger, lower_bound, upper_bound,
};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

pub trait LaneItem: OnBeat {
    /// Beats the element covers on the timeline.
    fn span(&self) -> f64 {
        0.0
    }
}

impl LaneItem for Note {
    fn span(&self) -> f64 {
        if self.is_hold() { self.duration.max(0.0) } else { 0.0 }
    }
}

impl LaneItem for crate::pattern::Bullet {}

impl LaneItem for Trigger {
    fn span(&self) -> f64 {
        if duration_of(self.kind) { self.duration.max(0.0) } else { 0.0 }
    }
}

/// Whether a trigger of this type lasts for a while.
pub fn duration_of(kind: i32) -> bool {
    matches!(kind, TRIGGER_BPM | TRIGGER_OPACITY | TRIGGER_SPEED | TRIGGER_TEXT)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lanes {
    /// Index of the first visible element.
    pub start: usize,
    /// Lane of each visible element.
    pub lanes: Vec<usize>,
    pub count: usize,
}

/// Total order for beats in the heap.
#[derive(Debug, PartialEq, PartialOrd)]
struct Beat(f64);

impl Eq for Beat {}

#[allow(clippy::derive_ord_xor_partial_ord)]
impl Ord for Beat {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// Lanes of the elements between two beats. Elements closer than `threshold` beats overlap.
pub fn assign_lanes<T: LaneItem>(items: &[T], from: f64, to: f64, threshold: f64) -> Lanes {
    let reach = items.iter().map(LaneItem::span).fold(0.0, f64::max);
    let start = lower_bound(items, from - reach);
    let end = upper_bound(items, to).max(start);
    let mut anchor = start;
    while anchor > 0 && anchor < items.len() && items[anchor].beat() - items[anchor - 1].beat() < threshold + reach {
        anchor -= 1;
    }

    let mut active: BinaryHeap<Reverse<(Beat, usize)>> = BinaryHeap::new();
    let mut free: BinaryHeap<Reverse<usize>> = BinaryHeap::new();
    let mut lanes = Vec::with_capacity(end - start);
    let mut next = 0;
    for (i, item) in items.iter().enumerate().take(end).skip(anchor) {
        while let Some(Reverse((last, lane))) = active.peek() {
            if item.beat() - last.0 < threshold {
                break;
            }
            free.push(Reverse(*lane));
            active.pop();
        }
        let lane = free.pop().map_or_else(
            || {
                next += 1;
                next - 1
            },
            |Reverse(lane)| lane,
        );
        active.push(Reverse((Beat(item.beat() + item.span()), lane)));
        if i >= start {
            lanes.push(lane);
        }
    }
    let count = lanes.iter().max().map_or(1, |lane| lane + 1);
    Lanes { start, lanes, count }
}
