//! Whose turn it is: a Receive Location lets one stream through at a time
//! (the owner, 2026-10-22), so a stream behind others waits for them first,
//! and how long is what the run itself put in front of it. What Xmip is held
//! to is the time from a stream's turn to its arrival
//! ([`GRACE`](super::GRACE), [`LOST`](super::LOST); ADR-0028, amendment
//! 2026-12-31).
//!
//! The streams waiting in a folder are not taken in the order they were
//! dropped: a listing gives them in the file system's, and the next listing
//! follows once all of it is taken. So a stream may see all that waited with
//! it go first, and then as many again; one that sees more go was passed
//! over.

use std::time::Instant;

/// The streams of one Receive Location, as the run has seen them go.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Queue {
    /// How many have arrived everywhere they were sent.
    gone: u64,
    /// The most that ever waited at once.
    most: u64,
    /// When the latest arrival was.
    latest: Option<Instant>,
}

/// A stream's place in its [`Queue`], from its drop.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    /// How many had gone as it was dropped.
    behind: u64,
    /// When it was found passed over.
    passed: Option<Instant>,
}

impl Queue {
    /// The place of a stream dropped into it now.
    pub(super) const fn joined(&self) -> Place {
        Place {
            behind: self.gone,
            passed: None,
        }
    }

    /// A stream arrived, `seen` then; `whole` where at the last Send Port it
    /// was owed to.
    pub(super) fn arrived(&mut self, seen: Instant, whole: bool) {
        self.latest = self.latest.max(Some(seen));
        self.gone += u64::from(whole);
    }

    /// `waiting` of its streams wait now.
    pub(super) fn holds(&mut self, waiting: u64) {
        self.most = self.most.max(waiting);
    }
}

impl Place {
    /// Found passed over at `now` where more of `queue` has gone since its
    /// drop than can have been ahead of it; said once.
    pub(super) fn look(&mut self, queue: &Queue, now: Instant) {
        if self.passed.is_none() && queue.gone - self.behind > 2 * queue.most {
            self.passed = Some(now);
        }
    }

    /// When its turn came: as it was found passed over; else as the latest
    /// of `queue` arrived, or as it was `dropped`, the later.
    pub(super) fn turn(&self, queue: &Queue, dropped: Instant) -> Instant {
        self.passed
            .unwrap_or_else(|| dropped.max(queue.latest.unwrap_or(dropped)))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_turn_comes_with_the_latest_arrival_or_the_drop_the_later() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut queue = Queue::default();
        let early = queue.joined();
        assert_eq!(early.turn(&queue, at(4)), at(4), "nothing has arrived");
        queue.arrived(at(51), true);
        queue.arrived(at(50), true);
        assert_eq!(
            early.turn(&queue, at(4)),
            at(51),
            "the latest, however told"
        );
        assert_eq!(queue.joined().turn(&queue, at(60)), at(60));
    }

    /// One passed over is never excused by those that go on arriving.
    #[test]
    fn a_stream_waits_two_listings_out_and_no_longer() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut queue = Queue::default();
        queue.holds(3);
        let mut place = queue.joined();
        for second in 1..=6 {
            queue.arrived(at(second), true);
            queue.arrived(at(second), false);
            place.look(&queue, at(second));
            assert_eq!(place.turn(&queue, start), at(second), "still its queue");
        }
        for second in 7..=90 {
            queue.arrived(at(second), true);
            place.look(&queue, at(second));
        }
        assert_eq!(
            place.turn(&queue, start),
            at(7),
            "from when it was passed over"
        );
    }
}
