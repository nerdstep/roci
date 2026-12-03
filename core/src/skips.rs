//! How often a mouse's reports go missing: an early sign of a weak wireless link.
//!
//! A pausing hand leaves gaps too, but it slows down first. So only what follows a fast
//! report counts. `PLAN.md` has the recordings behind the numbers here.

use std::collections::VecDeque;

/// Mouse counts per millisecond. With a report every 8 ms, 10 counts a report.
const FAST: f64 = 1.25;
/// A skip is at least this many times the usual interval...
const SKIP: f64 = 2.5;
/// ...and this long, so a mouse that reports every millisecond isn't judged on timer jitter.
const MIN_SKIP_US: f64 = 12_000.0;
/// After a longer gap there's no telling what the hand did.
const MAX_SKIP_US: u64 = 100_000;
/// Fast reports the rate covers: a minute or so of ordinary use.
const WINDOW: usize = 1000;
/// Fewer say too little.
const ENOUGH: usize = 300;
/// Intervals that the usual one is taken from.
const INTERVALS: usize = 63;
/// A first guess. Healthy was 0.05%, and a disturbed link 0.5% to 2.6%.
const WEAK: f64 = 0.01;

/// Follows one mouse.
#[derive(Default)]
pub struct Skips {
    last: Option<(u64, f64)>,
    intervals: VecDeque<u64>,
    /// For each of the latest fast reports, whether a skip followed.
    window: VecDeque<bool>,
    pub fast: usize,
    pub skipped: usize,
}

impl Skips {
    /// Takes the next report. True if reports went missing before it.
    pub fn push(&mut self, at_us: u64, dx: i32, dy: i32) -> bool {
        let distance = f64::from(dx).hypot(f64::from(dy));
        let Some((last_us, last_distance)) = self.last.replace((at_us, distance)) else {
            return false;
        };
        let gap = at_us.saturating_sub(last_us);
        let usual = self.usual_us();
        if gap <= MAX_SKIP_US {
            self.intervals.push_back(gap);
            if self.intervals.len() > INTERVALS {
                self.intervals.pop_front();
            }
        }
        let Some(usual) = usual else { return false };
        if last_distance / (usual / 1000.0) <= FAST {
            return false;
        }
        let skip = gap as f64 >= (usual * SKIP).max(MIN_SKIP_US) && gap <= MAX_SKIP_US;
        self.fast += 1;
        self.skipped += usize::from(skip);
        self.window.push_back(skip);
        if self.window.len() > WINDOW {
            self.window.pop_front();
        }
        skip
    }

    /// The median interval between reports, once there are enough.
    fn usual_us(&self) -> Option<f64> {
        if self.intervals.len() < INTERVALS {
            return None;
        }
        let mut sorted: Vec<u64> = self.intervals.iter().copied().collect();
        let (_, median, _) = sorted.select_nth_unstable(INTERVALS / 2);
        Some((*median).max(1) as f64)
    }

    /// The share of recent fast reports followed by a skip, once there are enough.
    pub fn rate(&self) -> Option<f64> {
        let skips = self.window.iter().filter(|&&skip| skip).count();
        (self.window.len() >= ENOUGH).then(|| skips as f64 / self.window.len() as f64)
    }

    pub fn weak(&self) -> bool {
        self.rate().is_some_and(|rate| rate >= WEAK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends `n` reports of `distance`, 8 ms apart, with `gap_us` before every `every`th.
    fn send(n: u64, distance: i32, every: u64, gap_us: u64) -> Skips {
        let mut skips = Skips::default();
        let mut at = 0;
        for i in 1..=n {
            at += if i % every == 0 { gap_us } else { 8_000 };
            skips.push(at, distance, 0);
        }
        skips
    }

    #[test]
    fn a_steady_mouse_has_none() {
        let skips = send(1000, 30, u64::MAX, 0);
        assert_eq!(skips.rate(), Some(0.0));
        assert!(!skips.weak());
    }

    #[test]
    fn missing_reports_while_fast_are_counted() {
        let skips = send(2000, 30, 50, 24_000);
        assert_eq!(skips.rate(), Some(0.02));
        assert!(skips.weak());
    }

    #[test]
    fn gaps_while_slow_are_pauses() {
        let skips = send(2000, 3, 50, 24_000);
        assert_eq!((skips.fast, skips.rate()), (0, None));
    }

    #[test]
    fn long_gaps_are_pauses() {
        assert_eq!(send(2000, 30, 50, 400_000).skipped, 0);
    }

    #[test]
    fn a_little_movement_says_nothing() {
        assert_eq!(send(200, 30, 10, 24_000).rate(), None);
    }
}
