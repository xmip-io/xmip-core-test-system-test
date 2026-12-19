use std::time::Duration;

/// Lifecycle state of one test-owned process, never an inferred node status.
#[derive(Clone, Copy, Debug)]
pub(super) enum State {
    Online,
    Stopping { deadline: Duration, until: Duration },
    Offline { until: Duration },
    Starting { deadline: Duration },
    Failed,
}
