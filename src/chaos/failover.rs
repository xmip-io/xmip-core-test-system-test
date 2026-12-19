//! Minute-spaced interruptions for watching storage election in Operations.
//! Only a healthy pair of dedicated storage children can take part.

use super::{Chaos, Duration, Error, Health, ProgramAudit, State, Stress, Targets};
use crate::served::Served;
use observe::Topology;
use observe::topology::StorageStanding::{Finding, Primary, Standby};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;

/// A storage drill. Recovery uses the same lifecycle as random outages.
#[derive(Debug)]
pub(super) struct Failover {
    control: Chaos,
    pair: Option<(usize, usize)>,
    stable: Duration,
    interrupted: Option<usize>,
    restarted_at: Option<Duration>,
    ready_at: Option<Duration>,
    verified: u64,
}

impl Default for Failover {
    fn default() -> Self {
        let mut control = Chaos::new(Stress::Chaos).expect("Chaos has a lifecycle");
        control.next = Duration::MAX;
        Self {
            control,
            pair: None,
            stable: Duration::ZERO,
            interrupted: None,
            restarted_at: None,
            ready_at: None,
            verified: 0,
        }
    }
}

impl Failover {
    // A delayed report is not an election. Preserve the last confirmed interval,
    // but never start or verify a switch from stale roles. Recovery must keep ticking.
    pub(super) fn sample(
        &mut self,
        targets: &mut impl Targets,
        pair: Pair,
        age: Duration,
        now: Duration,
        audit: &ProgramAudit,
    ) {
        if age <= Duration::from_secs(30) {
            self.advance(targets, pair, now, audit);
        } else if self.interrupted.is_some() {
            self.advance(targets, None, now, audit);
        }
    }

    pub(super) fn advance(
        &mut self,
        targets: &mut impl Targets,
        pair: Option<(usize, usize)>,
        now: Duration,
        audit: &ProgramAudit,
    ) {
        if self.control.failed.is_some() {
            return;
        }
        self.control.next = Duration::MAX;
        let restarting = self
            .interrupted
            .filter(|i| matches!(self.control.states[*i], State::Offline { .. }));
        self.control.advance(targets, now, audit);
        if let Some(index) = restarting
            && matches!(self.control.states[index], State::Starting { .. })
        {
            self.restarted_at = Some(now);
            println!("Storage restart at {now:?}: {}", targets.names()[index]);
        }
        if let Some(index) = self.interrupted
            && self.ready_at.is_none()
            && matches!(self.control.states[index], State::Online)
        {
            self.ready_at = Some(now);
            println!(
                "Storage accepting work at {now:?}: {}",
                targets.names()[index]
            );
        }
        if self.pair != pair && self.interrupted.is_none() {
            self.pair = pair;
            self.stable = now;
        }
        let Some((active, passive)) = pair else {
            return;
        };
        if let Some(old) = self.interrupted {
            if old == passive && matches!(self.control.states[old], State::Online) {
                let names = targets.names();
                self.verified += 1;
                self.pair = pair;
                self.interrupted = None;
                println!(
                    "Storage failover verified at {now:?}: {} active, {} restored as standby",
                    names[active], names[passive]
                );
                if let (Some(restart), Some(ready)) =
                    (self.restarted_at.take(), self.ready_at.take())
                {
                    let before = restart.saturating_sub(self.stable);
                    let startup = ready.saturating_sub(restart);
                    let confirmation = now.saturating_sub(ready);
                    println!(
                        "Storage timing: stop and planned pause {before:?}, \
                         restart to ready {startup:?}, role confirmation {confirmation:?}"
                    );
                }
                self.control
                    .event(audit, &names[active], "storage failover verified");
            }
            return;
        }
        if now < self.stable + Duration::from_secs(60)
            || ![active, passive]
                .into_iter()
                .all(|i| targets.running(i).unwrap_or(false) && targets.ready(i).unwrap_or(false))
        {
            return;
        }
        let names = targets.names();
        match targets.handover(active) {
            Ok(()) => {
                self.stable = now;
                self.interrupted = Some(active);
                self.control.turn += 1;

                self.control.states[active] = State::Stopping {
                    deadline: now + crate::served::STOPPING,
                    until: now + Duration::from_secs(3),
                };
                println!(
                    "Storage failover at {now:?}: handing over {} to {}",
                    names[active], names[passive]
                );
                self.control
                    .event(audit, &names[active], "storage failover injected");
            }
            Err(error) => {
                self.control.failed = Some(error.to_string());
                eprintln!("Storage failover refused: {error}");
            }
        }
    }

    /// Restore the owned child even when the roll ends during the outage.
    ///
    /// # Errors
    /// The switch was not observed, or recovery failed.
    pub(super) fn restore(
        &mut self,
        targets: &mut impl Targets,
        audit: &ProgramAudit,
    ) -> Result<(), Error> {
        self.control.restore(targets, audit)?;
        if self.verified == 0 {
            return Err(Error::refused("storage failover was not verified"));
        }
        Ok(())
    }
}

type Pair = Option<(usize, usize)>;

/// A successor may already serve while its predecessor is still offline.
/// Only a complete, healthy pair can start or verify a switch.
#[derive(Clone, Copy, Debug, Default)]
struct Report {
    primary: Option<usize>,
    pair: Pair,
}

impl Report {
    fn observed(
        (a, first): (usize, Option<observe::topology::StorageStanding>),
        (b, second): (usize, Option<observe::topology::StorageStanding>),
    ) -> Self {
        let (primary, pair) = match (first, second) {
            (Some(Primary), Some(Standby)) => (Some(a), Some((a, b))),
            (Some(Standby), Some(Primary)) => (Some(b), Some((b, a))),
            (Some(Primary), None | Some(Finding)) => (Some(a), None),
            (None | Some(Finding), Some(Primary)) => (Some(b), None),
            _ => (None, None),
        };
        Self { primary, pair }
    }
}

/// Own the test children on a separate clock so a slow roll cannot delay a restart.
#[derive(Debug)]
pub struct Drill {
    stores: Option<[(usize, String); 2]>,
    reports: Sender<Report>,
    worker: JoinHandle<(Served, Result<(), Error>)>,
}

impl Drill {
    /// Start a drill for exactly two dedicated stores in this run.
    pub fn start(mut nodes: Served, audit: ProgramAudit) -> Self {
        let stores = nodes
            .names()
            .into_iter()
            .enumerate()
            .filter(|(i, _)| {
                nodes
                    .capability(*i)
                    .roles()
                    .contains(&node::NodeRole::Storage)
            })
            .map(|(i, name)| (i, format!("node/{name}")))
            .collect::<Vec<_>>();
        let stores = if stores
            .iter()
            .all(|(i, _)| nodes.capability(*i).roles() == [node::NodeRole::Storage])
        {
            stores.try_into().ok()
        } else {
            None
        };
        let (reports, receive) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let mut drill = Failover::default();
            let mut report = Report::default();
            let mut seen = None;
            let mut reported = std::time::Instant::now();
            loop {
                match receive.recv_timeout(Duration::from_millis(100)) {
                    Ok(current) => {
                        report = current;
                        if let (Some(old), Some(active)) = (drill.interrupted, report.primary)
                            && old != active
                            && seen != Some(drill.stable)
                        {
                            seen = Some(drill.stable);
                            let elapsed =
                                drill.control.since.elapsed().saturating_sub(drill.stable);
                            println!(
                                "Storage successor first observed after {elapsed:?}: {}",
                                nodes.names()[active]
                            );
                        }
                        reported = std::time::Instant::now();
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                let now = drill.control.since.elapsed();
                drill.sample(&mut nodes, report.pair, reported.elapsed(), now, &audit);
            }
            let result = drill.restore(&mut nodes, &audit);
            (nodes, result)
        });
        Self {
            stores,
            reports,
            worker,
        }
    }

    /// Require published healthy roles before each minute-spaced switch.
    pub fn observe(&self, topology: Option<&Topology>) {
        let report = self.stores.as_ref().and_then(|[(a, first), (b, second)]| {
            let map = topology?;
            let role = |id: &str| {
                map.nodes
                    .iter()
                    .find(|item| item.id == id && item.state == Health::Fine)?
                    .standing
            };
            Some(Report::observed((*a, role(first)), (*b, role(second))))
        });
        if self.reports.send(report.unwrap_or_default()).is_err() {
            eprintln!("Storage drill stopped before the roll ended");
        }
    }

    /// Stop the timer and return all children to normal roll shutdown.
    ///
    /// # Errors
    /// A worker panic prevented recovery.
    pub fn finish(self) -> Result<(Served, Result<(), Error>), Error> {
        drop(self.reports);
        self.worker
            .join()
            .map_err(|why| Error::panicked("storage drill", &*why))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observing_a_successor_alone_never_confirms_recovery() {
        let alone = Report::observed((3, None), (7, Some(Primary)));
        assert_eq!(alone.primary, Some(7));
        assert_eq!(alone.pair, None);
        let joining = Report::observed((3, Some(Finding)), (7, Some(Primary)));
        assert_eq!(joining.primary, Some(7));
        assert_eq!(joining.pair, None);
        let both = Report::observed((3, Some(Standby)), (7, Some(Primary)));
        assert_eq!(both.pair, Some((7, 3)));
        let conflict = Report::observed((3, Some(Primary)), (7, Some(Primary)));
        assert_eq!(conflict.primary, None);
        assert_eq!(conflict.pair, None);
    }
}
