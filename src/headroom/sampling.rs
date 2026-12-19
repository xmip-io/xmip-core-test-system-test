//! Sampling the host can take many seconds. One background worker owns that
//! cost. Publishing a round only reads its latest completed sample.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use xcore::lock::Locked;

use super::{Headroom, sample};

/// A roll's CPU monitor. It never queues a second sample behind a slow one.
#[derive(Debug)]
pub struct Sampling {
    latest: Arc<Mutex<Option<(Instant, Headroom)>>>,
    stop: Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl Sampling {
    /// Start conservatively until the first reading is available.
    #[must_use]
    pub fn start() -> Self {
        let first = Headroom::from_free(0.0);
        let _initial = first.make_current();
        let latest = Arc::new(Mutex::new(None));
        let shared = Arc::clone(&latest);
        let (stop, ending) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            loop {
                let read = sample::fractions()
                    .map(|(free, used)| (Instant::now(), Headroom::from_usage(free, used)));
                *shared.locked() = read;
                if !matches!(
                    ending.recv_timeout(Duration::from_secs(1)),
                    Err(RecvTimeoutError::Timeout)
                ) {
                    break;
                }
            }
        });
        Self {
            latest,
            stop,
            worker: Some(worker),
        }
    }

    /// Keep a delayed or unavailable reading from increasing the traffic window.
    #[must_use]
    pub fn update(&self) -> Headroom {
        let latest = *self.latest.locked();
        budget(latest, Instant::now()).make_current()
    }
}

fn budget(latest: Option<(Instant, Headroom)>, now: Instant) -> Headroom {
    latest
        .filter(|(at, _)| now.saturating_duration_since(*at) <= Duration::from_secs(5))
        .map_or_else(|| Headroom::from_free(0.0), |(_, sample)| sample)
}

impl Drop for Sampling {
    fn drop(&mut self) {
        let _stopped = self.stop.send(());
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            eprintln!("CPU sampling stopped unexpectedly");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_recent_measurement_can_raise_the_load() {
        let now = Instant::now();
        let known = Headroom::from_free(0.8);
        assert_eq!(budget(None, now).share(100), 1);
        assert_eq!(budget(Some((now, known)), now).share(100), 40);
        let stale = now + Duration::from_secs(6);
        assert_eq!(budget(Some((now, known)), stale).share(100), 1);
    }
}
