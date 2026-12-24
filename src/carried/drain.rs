//! Only verified deliveries and distinct expected DMQ records renew the
//! idle budget. The producer has stopped and only finite case tails remain.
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

pub(super) struct Drain {
    since: Instant,
    confirmed: (u64, usize),
    budget: Duration,
}

impl Drain {
    pub(super) fn new(since: Instant, confirmed: (u64, usize), budget: Duration) -> Self {
        Self {
            since,
            confirmed,
            budget,
        }
    }

    pub(super) fn remaining(&mut self, now: Instant, confirmed: (u64, usize)) -> Option<Duration> {
        if confirmed != self.confirmed {
            self.confirmed = confirmed;
            self.since = now;
        }
        let left = self.budget.saturating_sub(now.duration_since(self.since));
        (!left.is_zero()).then_some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_progress_can_outlast_the_original_deadline_but_silence_cannot() {
        let start = Instant::now();
        let mut drain = Drain::new(start, (10, 0), LOST);
        let step = LOST * 3 / 4;
        assert_eq!(drain.remaining(start + step, (11, 0)), Some(LOST));
        assert_eq!(drain.remaining(start + step * 2, (12, 0)), Some(LOST));
        assert_eq!(drain.remaining(start + step * 3, (12, 1)), Some(LOST));
        assert_eq!(drain.remaining(start + step * 4, (12, 1)), Some(LOST / 4));
        assert_eq!(drain.remaining(start + step * 3 + LOST, (12, 1)), None);
    }
}
