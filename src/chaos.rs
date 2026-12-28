//! Disrupt only nodes owned by a test run, then prove they return.
//! The schedule is shared by the service rig and the simulated cluster.

mod blackout;
mod eligibility;
mod failover;
pub use failover::Drill;
#[cfg(test)]
use failover::Failover;
mod state;
#[cfg(test)]
mod tests;

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::time::{Duration, Instant};

use observe::{Health, HealthRecord, Snapshot};
use xaudit::program_audit::ProgramAudit;

use crate::{Error, Stress, process_audit};
use state::State;

/// Lifecycle operations on the child processes a test run owns. Implementations
/// retain their original launch configuration; no process is found by name.
pub trait Targets {
    /// The original configured names, in stable child-process order.
    fn names(&self) -> Vec<String>;
    /// Roles from the configuration used to start this child.
    fn capability(&self, index: usize) -> node::Capability;
    /// Request a planned handoff on a dedicated storage child.
    ///
    /// # Errors
    /// The target cannot perform a planned handoff.
    fn handover(&mut self, _index: usize) -> Result<(), Error> {
        Err(Error::refused("no storage handoff on this target"))
    }
    /// Abruptly crash one owned child.
    ///
    /// # Errors
    /// The child already exited or the operating system refused the crash.
    fn interrupt(&mut self, index: usize) -> Result<(), Error>;
    /// Whether the original child is still running.
    ///
    /// # Errors
    /// The operating system could not read the owned child's state.
    fn running(&mut self, index: usize) -> Result<bool, Error>;
    /// Start that child again with its original configuration and persistent data.
    ///
    /// # Errors
    /// It is already running or its original launch failed.
    fn restart(&mut self, index: usize) -> Result<(), Error>;
    /// Whether the restarted child accepts work.
    ///
    /// # Errors
    /// Its readiness evidence could not be read or the restart exited.
    fn ready(&mut self, index: usize) -> Result<bool, Error>;
    /// Why the restarted child does not accept work, in its own words.
    fn reason(&self, _index: usize) -> String {
        NO_REASON.to_string()
    }
}

/// What is said of a child that said nothing of why it did not come up.
pub(crate) const NO_REASON: &str = "it gave no reason";

/// What a planned stop that was not done in time came to.
const OVERRAN: &str = "did not stop in order within its limit, and was killed";

/// The lifecycle controller of one Chaos run. Each action and outcome is audited;
/// disruptions use a repeatable sequence and keep time independently of traffic.
#[derive(Debug)]
pub struct Chaos {
    stress: Stress,
    since: Instant,
    states: Vec<State>,
    next: Duration,
    turn: u64,
    random: u64,
    seed: u64,
    ending: bool,
    failed: Option<String>,
    /// The first planned stop that outlasted its limit.
    overran: Option<String>,
    last: String,
    last_storage: Option<usize>,
    managed_storage: bool,
    blackout: blackout::Blackout,
}

impl Chaos {
    /// Chaos and Panic own a lifecycle controller. Other levels keep their behavior.
    #[must_use]
    pub fn new(stress: Stress) -> Option<Self> {
        Self::seeded(
            stress,
            RandomState::new().hash_one((observe::now_unix_nanos(), std::process::id())),
        )
    }

    /// Replay a Chaos run's logged random seed, for a repeatable fault sequence.
    #[must_use]
    pub fn seeded(stress: Stress, seed: u64) -> Option<Self> {
        matches!(stress, Stress::Chaos | Stress::Panic).then(|| Self::controller(stress, seed))
    }

    fn controller(stress: Stress, seed: u64) -> Self {
        let mut chaos = Self {
            stress,
            since: Instant::now(),
            states: Vec::new(),
            next: Duration::from_secs(12),
            turn: 0,
            random: seed.max(1),
            seed,
            ending: false,
            failed: None,
            overran: None,
            last_storage: None,
            managed_storage: false,
            blackout: blackout::Blackout::new(stress),
            last: format!(
                "{} seed {seed}; waiting for its first disruption",
                stress.name()
            ),
        };
        chaos.next = if stress == Stress::Chaos {
            chaos.healthy_interval()
        } else {
            Duration::from_secs(5 + chaos.draw() % 8)
        };
        chaos
    }

    /// Advance lifecycle operations without waiting for a node to stop or start.
    pub fn tick(&mut self, targets: &mut impl Targets, audit: &ProgramAudit) {
        self.advance(targets, self.since.elapsed(), audit);
    }

    fn advance(&mut self, targets: &mut impl Targets, now: Duration, audit: &ProgramAudit) {
        let names = targets.names();
        if self.states.is_empty() && !names.is_empty() {
            process_audit::disruption(audit, self.stress.name(), &self.last, "", 0);
        }
        self.states.resize(names.len(), State::Online);
        if self.blackout_due(now) && !names.is_empty() {
            self.cut_power(targets, &names, now, audit);
            return;
        }
        for (index, name) in names.iter().enumerate() {
            let state = self.states[index];
            let next = self.transition(targets, index, state, now);
            match next {
                Ok(Some((state, action))) => {
                    self.states[index] = state;
                    // A failure of the run, kept to its end, and the node is
                    // brought back all the same: until 2026-12-27 it was
                    // left dead, and Storage with one node, for good.
                    if action == OVERRAN && self.overran.is_none() {
                        let said = format!("{}: {name}: {action}", self.stress.name());
                        self.overran = Some(said.clone());
                        process_audit::fail(audit, self.stress.name(), said);
                    }
                    if self.stress == Stress::Chaos && matches!(state, State::Online) {
                        self.next = now + self.healthy_interval();
                    }
                    self.event(audit, name, action);
                }
                Ok(None) => {}
                Err(problem) => {
                    let said = format!("{}: {name}: {problem}", self.stress.name());
                    self.states[index] = State::Failed;
                    self.failed = Some(said.clone());
                    self.last.clone_from(&said);
                    process_audit::fail(audit, self.stress.name(), said);
                }
            }
        }
        if self.blackout.recovering {
            if self
                .states
                .iter()
                .any(|state| !matches!(state, State::Online))
            {
                return;
            }
            self.blackout.recovering = false;
            self.event(audit, "cluster", "blackout recovery verified");
            self.next = now + Duration::from_secs(5 + self.draw() % 8);
            return;
        }
        if !self.ending && self.failed.is_none() && now >= self.next && !names.is_empty() {
            self.disrupt(targets, &names, now, audit);
        }
    }

    fn transition(
        &self,
        targets: &mut impl Targets,
        index: usize,
        state: State,
        now: Duration,
    ) -> Result<Option<(State, &'static str)>, Error> {
        match state {
            State::Stopping {
                deadline,
                until,
                killed,
            } => {
                if !targets.running(index)? {
                    Ok(Some((State::Offline { until }, "offline")))
                } else if now >= deadline {
                    targets.interrupt(index)?;
                    if killed {
                        return Err(Error::refused("did not exit after the injected crash"));
                    }
                    let killed = State::Stopping {
                        deadline: now + super::served::STOPPING,
                        until,
                        killed: true,
                    };
                    Ok(Some((killed, OVERRAN)))
                } else {
                    Ok(None)
                }
            }
            State::Offline { until } if self.ending || now >= until => {
                targets.restart(index)?;
                Ok(Some((
                    State::Starting {
                        deadline: now + super::served::STARTING,
                    },
                    "restart started",
                )))
            }
            State::Starting { deadline } => {
                if !targets.running(index)? {
                    if now >= deadline {
                        return Err(Error::refused(format!(
                            "exited during recovery until its start bound: {}",
                            targets.reason(index)
                        )));
                    }
                    targets.restart(index)?;
                    Ok(Some((
                        State::Starting { deadline },
                        "restart retried after startup exit",
                    )))
                } else if targets.ready(index)? {
                    Ok(Some((State::Online, "recovered and accepting work")))
                } else if now >= deadline {
                    Err(Error::refused(format!(
                        "did not become ready within the test's start bound: {}",
                        targets.reason(index)
                    )))
                } else {
                    Ok(None)
                }
            }
            _ => Ok(None),
        }
    }

    fn disrupt(
        &mut self,
        targets: &mut impl Targets,
        names: &[String],
        now: Duration,
        audit: &ProgramAudit,
    ) {
        if self.stress == Stress::Chaos {
            self.change(targets, names, now, audit);
            return;
        }
        self.turn += 1;
        let maximum = names.len();
        let burst = 1 + usize::try_from(self.draw() % maximum as u64).unwrap_or(0);
        let mut available: Vec<usize> = (0..names.len())
            .filter(|index| {
                matches!(self.states[*index], State::Online) && !self.reserved(targets, *index)
            })
            .collect();
        for _ in 0..burst.min(available.len()) {
            let chosen = usize::try_from(self.draw() % available.len() as u64).unwrap_or(0);
            let index = available.swap_remove(chosen);
            let outage = 3 + self.draw() % 10;
            let until = now + Duration::from_secs(outage);
            match targets.interrupt(index) {
                Ok(()) => {
                    self.states[index] = State::Stopping {
                        deadline: now + super::served::STOPPING,
                        until,
                        killed: true,
                    };
                    self.event(audit, &names[index], "abrupt crash injected");
                }
                Err(problem) => {
                    let said = format!("{}: {}: {problem}", self.stress.name(), names[index]);
                    self.failed = Some(said.clone());
                    process_audit::fail(audit, self.stress.name(), said);
                    break;
                }
            }
        }
        self.next = now + Duration::from_secs(2 + self.draw() % 11);
    }

    fn change(
        &mut self,
        targets: &mut impl Targets,
        names: &[String],
        now: Duration,
        audit: &ProgramAudit,
    ) {
        // An outage is one episode: no new failure while stopping, offline or
        // recovering. The healthy interval begins only after readiness returns.
        if self
            .states
            .iter()
            .any(|state| !matches!(state, State::Online))
        {
            return;
        }
        let available: Vec<usize> = (0..names.len())
            .flat_map(|index| std::iter::repeat_n(index, self.weight(targets, index)))
            .collect();
        if available.is_empty() {
            self.next = now + self.healthy_interval();
            return;
        }
        self.turn += 1;
        let chosen = usize::try_from(self.draw() % available.len() as u64).unwrap_or(0);
        let index = available[chosen];
        match targets.interrupt(index) {
            Ok(()) => {
                if targets
                    .capability(index)
                    .roles()
                    .contains(&node::NodeRole::Storage)
                {
                    self.last_storage = Some(index);
                }
                self.states[index] = State::Stopping {
                    deadline: now + super::served::STOPPING,
                    until: now + Duration::from_secs(5),
                    killed: true,
                };
                self.next = Duration::MAX;
                self.event(audit, &names[index], "isolated abrupt crash injected");
            }
            Err(problem) => {
                let said = format!("chaos: {}: {problem}", names[index]);
                self.states[index] = State::Failed;
                self.failed = Some(said.clone());
                process_audit::fail(audit, "chaos", said);
            }
        }
    }

    fn healthy_interval(&mut self) -> Duration {
        Duration::from_secs(20 + self.draw() % 21)
    }

    fn draw(&mut self) -> u64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random
    }

    fn event(&mut self, audit: &ProgramAudit, name: &str, action: &str) {
        self.last = format!(
            "{} seed {}: {name}: {action}; disruption {}",
            self.stress.name(),
            self.seed,
            self.turn
        );
        process_audit::disruption(audit, self.stress.name(), &self.last, name, self.turn);
    }

    /// Publish the actual controller state alongside the nodes' own health.
    pub fn record(&self, snapshot: &mut Snapshot, root: &str, now: i64) {
        snapshot.record_health(self.health(root, now));
    }

    fn health(&self, root: &str, now: i64) -> HealthRecord {
        let pending = self
            .states
            .iter()
            .filter(|state| !matches!(state, State::Online))
            .count();
        HealthRecord {
            scope: format!("{root}/{}", self.stress.name()),
            health: if self.failed.is_some() {
                Health::Done
            } else {
                Health::Working
            },
            severity: if self.failed.is_some() { 90 } else { 20 },
            evidence: format!("{}; {pending} node(s) unavailable or recovering", self.last),
            observed_unix_nanos: now,
        }
    }

    /// Restore interrupted nodes before delivery is settled. A missed recovery
    /// remains a failure even where shutdown subsequently restores that node.
    ///
    /// # Errors
    /// Any failed disruption, refused restart or missed readiness bound.
    pub fn restore(
        &mut self,
        targets: &mut impl Targets,
        audit: &ProgramAudit,
    ) -> Result<(), Error> {
        self.ending = true;
        for (index, state) in self.states.iter_mut().enumerate() {
            if matches!(state, State::Failed) {
                *state = if targets.running(index)? {
                    State::Online
                } else {
                    State::Offline {
                        until: Duration::ZERO,
                    }
                };
            }
        }
        let deadline = Instant::now() + super::served::STARTING + super::served::STOPPING;
        while self
            .states
            .iter()
            .any(|state| !matches!(state, State::Online | State::Failed))
        {
            self.tick(targets, audit);
            if Instant::now() >= deadline {
                self.failed = Some(format!(
                    "{}: nodes did not recover before shutdown",
                    self.stress.name()
                ));
                break;
            }
            if self
                .states
                .iter()
                .any(|state| !matches!(state, State::Online | State::Failed))
            {
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        self.failed
            .as_ref()
            .or(self.overran.as_ref())
            .map_or(Ok(()), |said| Err(Error::refused(said)))
    }
}
