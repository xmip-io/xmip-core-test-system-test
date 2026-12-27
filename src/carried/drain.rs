//! Only verified deliveries and distinct expected DMQ records renew the
//! idle budget. The producer has stopped and only finite case tails remain,
//! so a total limit stands beside it: what was left as the drain began, at
//! the pace the run delivered before it, four times over. Until 2026-12-27
//! one delivery just inside each idle budget kept a drain going for as long
//! as it went on (open problem 707).
use std::time::{Duration, Instant};

use super::LOST;

pub(super) fn budget(slowest: Option<Duration>) -> Duration {
    std::env::var("XMIP_SYSTEM_TEST_DRAIN_IDLE_MS")
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .filter(|ms| *ms > 0)
        .map_or_else(
            || LOST.max(slowest.unwrap_or_default().saturating_mul(2)),
            Duration::from_millis,
        )
}

/// How long a drain of `left` may take in all: an idle budget, and four times
/// what `left` takes at the pace of the run before it, which delivered
/// `whole` in `ran`.
pub(super) fn total(budget: Duration, left: usize, (whole, ran): (u64, Duration)) -> Duration {
    let each = ran / u32::try_from(whole).unwrap_or(u32::MAX).max(1);
    let left = u32::try_from(left).unwrap_or(u32::MAX);
    budget.saturating_add(each.saturating_mul(left).saturating_mul(4))
}

pub(super) struct Drain {
    since: Instant,
    confirmed: (u64, usize),
    budget: Duration,
    /// When it ends whatever is still delivered.
    end: Instant,
}

impl Drain {
    /// Begun at `since`, `confirmed` by then, held to `budget` idle and
    /// `total` in all.
    pub(super) fn new(
        since: Instant,
        confirmed: (u64, usize),
        (budget, total): (Duration, Duration),
    ) -> Self {
        Self {
            since,
            confirmed,
            budget,
            end: since + total,
        }
    }

    /// Whether its total limit ended it.
    pub(super) fn overran(&self, now: Instant) -> bool {
        now >= self.end
    }

    pub(super) fn remaining(&mut self, now: Instant, confirmed: (u64, usize)) -> Option<Duration> {
        if confirmed != self.confirmed {
            self.confirmed = confirmed;
            self.since = now;
        }
        let idle = self.budget.saturating_sub(now.duration_since(self.since));
        let left = idle.min(self.end.saturating_duration_since(now));
        (!left.is_zero()).then_some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_progress_can_outlast_the_original_deadline_but_silence_cannot() {
        let start = Instant::now();
        let mut drain = Drain::new(start, (10, 0), (LOST, LOST * 100));
        let step = LOST * 3 / 4;
        assert_eq!(drain.remaining(start + step, (11, 0)), Some(LOST));
        assert_eq!(drain.remaining(start + step * 2, (12, 0)), Some(LOST));
        assert_eq!(drain.remaining(start + step * 3, (12, 1)), Some(LOST));
        assert_eq!(drain.remaining(start + step * 4, (12, 1)), Some(LOST / 4));
        assert_eq!(drain.remaining(start + step * 3 + LOST, (12, 1)), None);
    }

    #[test]
    fn a_trickle_ends_at_the_total_limit_and_a_drain_at_the_runs_own_pace_fits_it() {
        // 100 delivered in 100 seconds, 30 left: the budget and 120 seconds.
        let ran = (100, Duration::from_secs(100));
        let total = total(LOST, 30, ran);
        assert_eq!(total, LOST + Duration::from_secs(120));
        assert_eq!(super::total(LOST, 0, (0, Duration::ZERO)), LOST);
        let start = Instant::now();
        let mut drain = Drain::new(start, (100, 0), (LOST, total));
        let step = LOST.checked_sub(Duration::from_secs(1)).expect("a minute");
        assert_eq!(drain.remaining(start + step, (101, 0)), Some(LOST));
        assert!(drain.remaining(start + step * 2, (102, 0)).is_some());
        assert!(drain.remaining(start + step * 3, (103, 0)).is_some());
        let now = start + step * 4;
        assert_eq!(drain.remaining(now, (104, 0)), None, "delivering still");
        assert!(drain.overran(now));
    }
}
