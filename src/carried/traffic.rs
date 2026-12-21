//! Configured traffic runs independently of the monitor's sampling and drawing.
//! A bounded in-flight window ramps within the existing headroom budget.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use observe::{Activity, Health, HealthRecord, Item, Snapshot, now_unix_nanos};
use xcore::lock::Locked;

use super::Carried;
use crate::{Error, Headroom, Stress};

#[derive(Debug)]
pub struct Traffic {
    activity: Arc<Mutex<Vec<Item>>>,
    latest: Arc<Mutex<Snapshot>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<Carried, Error>>>,
}

impl Traffic {
    /// Begin with the existing level's burst, then grow a bounded window.
    /// # Panics
    /// If the operating system cannot start the producer thread.
    #[must_use]
    pub fn start(carried: Carried, root: &str, stress: Stress) -> Self {
        let activity = Arc::new(Mutex::new(Vec::new()));
        let latest = Arc::new(Mutex::new(Snapshot::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (published, stopping) = (Arc::clone(&latest), Arc::clone(&stop));
        let observed = Arc::clone(&activity);
        let root = root.to_string();
        let worker = std::thread::spawn(move || {
            let mut ending = Ending(Some(carried));
            let Some(carried) = ending.0.as_mut() else {
                return Err(Error::refused("the producer has no configured traffic"));
            };
            let mut ramp = Ramp::new(stress);
            let mut next = Instant::now();
            let mut snapshot = Snapshot::new();
            while !stopping.load(Ordering::Acquire) {
                carried.pending_limit = Some(ramp.window(Headroom::current(), Instant::now()));
                carried.round(&root, &mut snapshot, now_unix_nanos());
                if Instant::now() >= next {
                    *published.locked() = snapshot.clone();
                    *observed.locked() =
                        carried
                            .activity()
                            .recent(&root, None, observe::DEFAULT_ITEM_CAPACITY);
                    next = Instant::now() + Duration::from_millis(100);
                }
                std::thread::park_timeout(ramp.pause);
            }
            ending
                .0
                .take()
                .ok_or_else(|| Error::refused("the producer lost its traffic"))
        });
        Self {
            activity,
            latest,
            stop,
            worker: Some(worker),
        }
    }

    /// Read only the latest verdicts; never wait for the producer's network I/O.
    pub fn record(&self, root: &str, snapshot: &mut Snapshot, now: i64) {
        snapshot.merge(&self.latest.locked());
        if self.worker.as_ref().is_some_and(JoinHandle::is_finished) {
            snapshot.record_health(HealthRecord {
                scope: format!("{root}/traffic"),
                health: Health::Done,
                severity: 100,
                evidence: "the configured traffic generator stopped unexpectedly".to_string(),
                observed_unix_nanos: now,
            });
        }
    }

    #[must_use]
    pub fn activity(&self) -> Activity {
        let mut activity = Activity::with_capacity(observe::DEFAULT_ITEM_CAPACITY);
        for item in self.activity.locked().iter().rev() {
            activity.record(item.clone());
        }
        activity
    }

    /// Stop offering work before the roll restores nodes and drains its queues.
    /// # Errors
    /// Where the producer panicked; its far ends are ended during unwinding.
    pub fn finish(mut self) -> Result<Carried, Error> {
        self.stop.store(true, Ordering::Release);
        let worker = self
            .worker
            .take()
            .ok_or_else(|| Error::refused("the producer was already joined"))?;
        worker.thread().unpark();
        worker.join().map_err(|why| {
            Error::refused(format!(
                "the traffic generator panicked: {}",
                xcore::told::said(&*why)
            ))
        })?
    }
}

#[cfg(test)]
mod tests;

impl Drop for Traffic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            if let Ok(Ok(mut carried)) = worker.join()
                && let Err(why) = carried.end()
            {
                eprintln!("system-test: {why}");
            }
        }
    }
}

/// A producer panic must end the far ends too.
struct Ending(Option<Carried>);

impl Drop for Ending {
    fn drop(&mut self) {
        if let Some(carried) = self.0.as_mut()
            && let Err(why) = carried.end()
        {
            eprintln!("system-test: {why}");
        }
    }
}

struct Ramp {
    normal_since: Option<Instant>,
    most: usize,
    window: usize,
    next: Instant,
    pause: Duration,
}

impl Ramp {
    fn new(stress: Stress) -> Self {
        let (most, pause) = match stress {
            Stress::Normal => (64, 20),
            Stress::Brutal | Stress::Chaos | Stress::Panic => (1024, 1),
        };
        Self {
            normal_since: (stress == Stress::Normal).then(Instant::now),
            most,
            window: stress.documents_per_round(),
            next: Instant::now() + Duration::from_secs(1),
            pause: Duration::from_millis(pause),
        }
    }

    fn window(&mut self, headroom: Headroom, now: Instant) -> usize {
        let ceiling = if let Some(started) = self.normal_since {
            match now.saturating_duration_since(started).as_secs() % 120 {
                0..=29 => 8,
                30..=59 => 32,
                60..=89 => self.most,
                _ => 4,
            }
        } else {
            self.most
        };
        let allowed = headroom.share(ceiling);
        if now >= self.next {
            self.window = if headroom.over_budget() {
                (self.window / 2).max(1)
            } else {
                self.window.saturating_mul(2).min(allowed)
            };
            self.next = now + Duration::from_secs(1);
        }
        self.window = self.window.min(allowed).max(1);
        self.window
    }
}
