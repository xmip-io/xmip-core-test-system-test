//! The Retention test: retention and archiving, done methodically over a
//! **simulated clock** so a long records horizon plays out in a short run.
//!
//! ADR-0028; ADR-0013 and the observability model own retention; ADR-0040 sets
//! the boundary. Where `RoundTrip` watches a message cross the wire, Retention
//! watches it age: an item is **retained** while it is young, and **archived**
//! once it passes its retention window. There is no third act — **Xmip retains
//! and archives, it does not delete** (ADR-0040). Once archived, what becomes of
//! the archive is the archive owner's decision, not Xmip's.
//!
//! Time is simulated. Each `tick` is handed how much simulated time has elapsed
//! (the roll's `Budget` factor, ADR-0028: factor 1.0 is real time, retracted it
//! runs faster), so fifteen real minutes can carry three simulated years. Items
//! are created at a steady **one per content class per simulated day**, and aged
//! against a realistic window — retained 90 days, then archived — so an operator
//! watches records born, live out their retention, and cross into the archive.
//!
//! Two stages, per content class: **retain** and **archive**. Green while every
//! item is in the bucket its age dictates; **red** on a leak — an item past its
//! retention window still live (retain), or an archive the store refused
//! (archive). Under pressure the test misses a sweep now and then,
//! deterministically, so the leaks it is meant to catch actually occur.

use std::collections::BTreeMap;
use std::time::Duration;

use archive::{ArchiveItem, ArchiveStore};
use archive_file::FileArchive;
use file::temporary::Folder;
use observe::{HealthRecord, Snapshot};
use retain::{RetentionAction, RetentionPolicy, RetentionRule, Rules};

use crate::fault::fires_keyed;
use crate::schedule::CONTRACTS;
use crate::standing::{Mark, Standing};
use crate::stress::{Stress, scaled_rate};
use crate::verdict::Contract;
use observe::now_unix_nanos;

/// Seconds in a day — the unit the simulated clock is quantized to for creation.
const SECONDS_PER_DAY: u64 = 86_400;

/// How often, in percent of rounds at the base rate, a pressured Retention test
/// misses a sweep of one class.
const MISS_RATE: u8 = 5;

/// How long an item is retained before it is archived, in **days** of simulated
/// time. A realistic records lifecycle: live for a quarter, then archived.
const KEEP_DAYS: u64 = 90;

/// A ceiling on how many simulated days one tick may create at once, so a large
/// jump in simulated time cannot burst the working set in a single round.
const MAX_DAYS_PER_TICK: u64 = 60;

/// Configure the production rule evaluator for the scenario's content classes.
fn policy() -> Rules {
    Rules(
        CONTRACTS
            .iter()
            .map(|contract| RetentionRule {
                data_type: contract.name().to_string(),
                age: Duration::from_secs(KEEP_DAYS * SECONDS_PER_DAY),
                action: RetentionAction::Archive,
            })
            .collect(),
    )
}

/// One item the test is looking after, stamped with the simulated second it
/// was created so its age is simulated, not real.
#[derive(Debug)]
struct Item {
    contract: Contract,
    created_secs: u64,
    id: u64,
}

/// A stage of the retention lifecycle. Two, and only two — Xmip does not delete
/// (ADR-0040).
#[derive(Clone, Copy)]
enum Sweep {
    Retain,
    Archive,
}

impl Sweep {
    const ALL: [Sweep; 2] = [Sweep::Retain, Sweep::Archive];
    fn name(self) -> &'static str {
        match self {
            Sweep::Retain => "retain",
            Sweep::Archive => "archive",
        }
    }
}

/// The Retention test: it creates an item per class each simulated day, ages the lot
/// against the window, and sweeps them from retained to archived, driving the
/// real policy and store. Archived items accumulate — Xmip hands them off and
/// never deletes them.
#[derive(Debug)]
pub struct Retention {
    node: String,
    policy: Rules,
    folder: Folder,
    live: Vec<Item>,
    archived: Vec<Item>,
    round: u64,
    emitted_days: u64,
    next_id: u64,
    /// The level, when one was set: its missed-sweep rate. `None` misses none.
    stress: Option<Stress>,
    standings: BTreeMap<String, Standing>,
}

impl Retention {
    /// A Retention test publishing under `node`, missing no sweeps.
    #[must_use]
    pub fn new(node: impl Into<String>) -> Self {
        Self {
            node: node.into(),
            policy: policy(),
            folder: Folder::new("retention"),
            live: Vec::new(),
            archived: Vec::new(),
            round: 0,
            emitted_days: 0,
            next_id: 0,
            stress: None,
            standings: BTreeMap::new(),
        }
    }

    /// The same test, occasionally missing a sweep so leaks occur:
    /// [`Retention::at`] `Chaos`.
    #[must_use]
    pub fn under_pressure(self) -> Self {
        self.at(Stress::Chaos)
    }

    /// The same test at a level: sweeps missed at the level's rate.
    #[must_use]
    pub fn at(mut self, stress: Stress) -> Self {
        self.stress = Some(stress);
        self
    }

    /// One round at simulated time `simulated`: create an item per class for each
    /// simulated day newly reached, age everything, sweep it, and publish a
    /// verdict per (stage, class).
    pub fn tick(&mut self, simulated: Duration) -> Snapshot {
        self.round += 1;
        let now = now_unix_nanos();
        let now_secs = simulated.as_secs();

        self.create_through(now_secs);

        let mut leaks = Leaks::default();
        self.sweep_live(now_secs, &mut leaks);

        let mut snapshot = Snapshot::new();
        for sweep in Sweep::ALL {
            for &contract in &CONTRACTS {
                let scope = format!("{}/{}/{}", self.node, sweep.name(), contract.name());
                let record = self.verdict(&scope, sweep, contract, &leaks, now);
                snapshot.record_health(record);
            }
        }
        snapshot
    }

    /// Create one item per class for every simulated day newly reached, bounded
    /// so a large jump cannot burst the working set in one round.
    fn create_through(&mut self, now_secs: u64) {
        let today = now_secs / SECONDS_PER_DAY;
        let target = today.min(self.emitted_days + MAX_DAYS_PER_TICK);
        while self.emitted_days < target {
            self.emitted_days += 1;
            let created_secs = self.emitted_days * SECONDS_PER_DAY;
            for &contract in &CONTRACTS {
                self.live.push(Item {
                    contract,
                    created_secs,
                    id: self.next_id,
                });
                self.next_id += 1;
            }
        }
    }

    fn age_of(now_secs: u64, item: &Item) -> Duration {
        Duration::from_secs(now_secs.saturating_sub(item.created_secs))
    }

    /// Sweep live items: retain the young, archive the aged. Nothing is deleted.
    fn sweep_live(&mut self, now_secs: u64, leaks: &mut Leaks) {
        let mut due = Vec::new();
        for item in std::mem::take(&mut self.live) {
            let age = Self::age_of(now_secs, &item);
            let name = item.contract.name();
            let expired = age.as_secs() / SECONDS_PER_DAY >= KEEP_DAYS;
            let archive = self.policy.action_for(name, age) == RetentionAction::Archive;
            if archive != expired || (expired && self.miss("archive-skip", item.contract)) {
                leaks.retain.insert(name);
            } else if archive && self.miss("archive-fault", item.contract) {
                leaks.archive.insert(name);
            } else if archive {
                due.push(item);
                continue;
            }
            self.live.push(item);
        }

        if due.is_empty() {
            return;
        }
        if self.restored(&due) {
            self.archived.extend(due);
        } else {
            for item in due {
                leaks.archive.insert(item.contract.name());
                self.live.push(item);
            }
        }
    }

    /// One durable file per sweep, with every record in arrival order.
    /// Reopen the store and check its receipt before releasing any live item.
    fn restored(&self, due: &[Item]) -> bool {
        let mut bytes = Vec::new();
        for item in due {
            bytes.extend_from_slice(&item.id.to_le_bytes());
            bytes.extend_from_slice(&item.created_secs.to_le_bytes());
            bytes.extend_from_slice(item.contract.name().as_bytes());
            bytes.push(0);
        }
        let batch = ArchiveItem {
            data_type: "retention".to_string(),
            identifier: self.round.to_string(),
            bytes,
            metadata: vec![("records".to_string(), due.len().to_string())],
        };
        FileArchive::new(&self.folder)
            .archive(batch.clone())
            .and_then(|receipt| FileArchive::new(&self.folder).restore(&receipt))
            .is_ok_and(|restored| restored == batch)
    }

    /// Whether a sweep of the given kind is missed for this class this round.
    fn miss(&self, kind: &str, contract: Contract) -> bool {
        let Some(stress) = self.stress else {
            return false;
        };
        let rate = scaled_rate(MISS_RATE, stress);
        fires_keyed(rate, &[kind, "/", contract.name()], self.round)
    }

    /// The verdict for one (stage, class) this round, folded over time.
    fn verdict(
        &mut self,
        scope: &str,
        sweep: Sweep,
        contract: Contract,
        leaks: &Leaks,
        now: i64,
    ) -> HealthRecord {
        let name = contract.name();
        let (leaked, line) = match sweep {
            Sweep::Retain => (
                leaks.retain.contains(name),
                self.retain_line(contract, leaks),
            ),
            Sweep::Archive => (
                leaks.archive.contains(name),
                self.archive_line(contract, leaks),
            ),
        };

        let mark = if leaked { Mark::Fail } else { Mark::Pass };
        let standing = self.standings.entry(scope.to_string()).or_default();
        standing.record(mark, line);
        standing.health(scope, now)
    }

    fn count_live(&self, contract: Contract) -> usize {
        self.live.iter().filter(|i| i.contract == contract).count()
    }

    fn count_archived(&self, contract: Contract) -> usize {
        self.archived
            .iter()
            .filter(|i| i.contract == contract)
            .count()
    }

    fn retain_line(&self, contract: Contract, leaks: &Leaks) -> String {
        if leaks.retain.contains(contract.name()) {
            "retention leak: a decision missed its retention window".to_string()
        } else {
            format!("{} retained within the window", self.count_live(contract))
        }
    }

    fn archive_line(&self, contract: Contract, leaks: &Leaks) -> String {
        if leaks.archive.contains(contract.name()) {
            "archive leak: an item could not be archived and restored".to_string()
        } else {
            format!("{} archived", self.count_archived(contract))
        }
    }
}

/// The leaks found this round, by class token.
#[derive(Default)]
struct Leaks {
    retain: std::collections::BTreeSet<&'static str>,
    archive: std::collections::BTreeSet<&'static str>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::scope;
    use observe::Health;

    /// Drive the test across `ticks` rounds, advancing simulated time by
    /// `days_per_tick` each round.
    fn run(retention: &mut Retention, days_per_tick: u64, ticks: u64) -> Snapshot {
        let mut snapshot = Snapshot::new();
        for round in 1..=ticks {
            let simulated = Duration::from_secs(round * days_per_tick * SECONDS_PER_DAY);
            snapshot = retention.tick(simulated);
        }
        snapshot
    }

    #[test]
    fn a_methodical_run_retains_then_archives_without_a_leak() {
        let mut retention = Retention::new(scope("retention"));
        // Three simulated years at ten days a tick — long past the retention window.
        let snapshot = run(&mut retention, 10, 120);
        assert_eq!(
            snapshot.worst(&scope("retention")),
            Some(Health::Fine),
            "a clean run never leaks"
        );
        assert!(
            !retention.archived.is_empty(),
            "items past the window are archived, not deleted"
        );
    }

    #[test]
    fn a_bad_policy_and_a_broken_archive_cannot_report_success() {
        let mut test = Retention::new(scope("retention"));
        test.create_through(SECONDS_PER_DAY);
        let expired = (KEEP_DAYS + 1) * SECONDS_PER_DAY;
        test.policy = Rules(Vec::new());
        let mut leaks = Leaks::default();
        test.sweep_live(expired, &mut leaks);
        assert_eq!(leaks.retain.len(), CONTRACTS.len());
        test.policy = policy();
        std::fs::write(test.folder.join("retention"), b"blocked").expect("occupy directory");
        test.sweep_live(expired, &mut leaks);
        assert_eq!(leaks.archive.len(), CONTRACTS.len());
        assert_eq!(test.live.len(), CONTRACTS.len());
    }

    #[test]
    fn the_windows_policy_keeps_then_archives_and_never_deletes() {
        let policy = policy();
        let at_days = |days: u64| Duration::from_secs(days * SECONDS_PER_DAY);
        assert_eq!(
            policy.action_for("json", Duration::ZERO),
            RetentionAction::Keep
        );
        assert_eq!(
            policy.action_for("json", at_days(KEEP_DAYS)),
            RetentionAction::Archive
        );
        // Far past the window it is still Archive — there is no Delete to reach.
        assert_eq!(
            policy.action_for("json", at_days(KEEP_DAYS * 100)),
            RetentionAction::Archive
        );
    }

    #[test]
    fn items_age_on_the_simulated_clock_not_the_round_count() {
        // Many rounds, but simulated time barely moves: nothing ages out of the
        // window, so nothing is archived. Round count alone would have archived them.
        let mut retention = Retention::new(scope("retention"));
        for _ in 0..50 {
            retention.tick(Duration::from_secs(SECONDS_PER_DAY)); // one simulated day, held
        }
        assert!(
            retention.archived.is_empty(),
            "at one simulated day, nothing has passed the 90-day retention window"
        );
    }

    #[test]
    fn the_live_set_stays_bounded_and_the_archive_only_grows() {
        let mut retention = Retention::new(scope("retention"));
        run(&mut retention, 5, 200);
        let archived_first = retention.archived.len();
        // Live is items younger than KEEP_DAYS — bounded by the window regardless
        // of how long it runs.
        assert!(retention.live.len() as u64 <= (KEEP_DAYS + 1) * CONTRACTS.len() as u64);
        // The archive only ever grows; Xmip never deletes from it.
        run(&mut retention, 5, 100);
        assert!(
            retention.archived.len() >= archived_first,
            "the archive is never purged"
        );
    }

    #[test]
    fn under_pressure_a_leak_surfaces() {
        let mut retention = Retention::new(scope("retention")).under_pressure();
        // A leak is red on the round it happens and fades to yellow after, so the
        // proof is that some round went red, not the state of the last one.
        let mut ever_red = false;
        for round in 1..=130 {
            let simulated = Duration::from_secs(round * 10 * SECONDS_PER_DAY);
            let snapshot = retention.tick(simulated);
            // A Done leaf rolls up to Holding at the node (ADR-0041).
            if snapshot.worst(&scope("retention")) == Some(Health::Holding) {
                ever_red = true;
            }
        }
        assert!(ever_red, "missed sweeps must surface as a leak");
    }

    /// Drive the test at a level for `rounds` at `days_per_tick`, every
    /// round's rollup honest and every leak carrying its line; returns
    /// whether a leak ever surfaced.
    fn stress_rounds(retention: &mut Retention, days_per_tick: u64, rounds: u64) -> bool {
        let mut ever_red = false;
        for round in 1..=rounds {
            let simulated = Duration::from_secs(round * days_per_tick * SECONDS_PER_DAY);
            let snapshot = retention.tick(simulated);
            let lying = crate::storm::violations(&snapshot, &scope("retention"));
            assert!(lying.is_empty(), "round {round}: {}", lying.join("; "));
            if snapshot.worst(&scope("retention")) == Some(Health::Holding) {
                ever_red = true;
                let leaks: Vec<_> = snapshot
                    .health(&scope("retention"))
                    .into_iter()
                    .filter(|r| r.health == Health::Done)
                    .collect();
                assert!(
                    leaks
                        .iter()
                        .all(|r| r.evidence.contains("leak") || r.evidence.contains("refused")),
                    "a red names the leak or the refusal: {leaks:?}"
                );
            }
        }
        ever_red
    }

    #[test]
    fn chaos_missed_sweeps_leak_within_the_rounds_and_are_named() {
        // Thirty days a tick: the first items cross the ninety-day window on
        // the fourth round, leaving most of Chaos's rounds for sweeps to miss
        // at three times the rate.
        let mut retention = Retention::new(scope("retention")).at(Stress::Chaos);
        let leaked = stress_rounds(&mut retention, 30, Stress::Chaos.rounds());
        assert!(leaked, "at Chaos a leak surfaces within the level's rounds");
        assert!(!retention.archived.is_empty(), "and the rest was archived");
    }

    #[test]
    #[ignore = "brutal: the ceiling miss rate over the level's rounds, for the runner"]
    fn brutal_keeps_up_with_sweeps_over_the_rounds() {
        let mut retention = Retention::new(scope("retention")).at(Stress::Brutal);
        assert!(!stress_rounds(&mut retention, 10, Stress::Brutal.rounds()));
    }
}
