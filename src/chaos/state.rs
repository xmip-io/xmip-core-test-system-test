use std::time::Duration;

/// Lifecycle state of one test-owned process, never an inferred node status.
#[derive(Clone, Copy, Debug)]
pub(super) enum State {
    Online,
    Stopping {
        deadline: Duration,
        until: Duration,
        /// Whether it was killed, or asked to stop in order: that one is
        /// killed where it outlasts its deadline.
        killed: bool,
    },
    Offline {
        until: Duration,
    },
    Starting {
        deadline: Duration,
    },
    Failed,
}
