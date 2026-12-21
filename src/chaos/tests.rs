mod schedule;
use super::*;

#[derive(Debug)]
struct Owned {
    running: Vec<bool>,
    capabilities: Vec<node::Capability>,
    switches: usize,
    crashes: usize,
    disrupted: Vec<usize>,

    restarts: usize,
    fail_start: bool,
    accepts: bool,
}

impl Owned {
    fn new(count: usize) -> Self {
        Self {
            running: vec![true; count],
            capabilities: vec![node::Capability::of(&[node::NodeRole::Receiving]); count],
            switches: 0,
            crashes: 0,
            disrupted: Vec::new(),

            restarts: 0,
            fail_start: false,
            accepts: true,
        }
    }
}

impl Targets for Owned {
    fn names(&self) -> Vec<String> {
        (0..self.running.len())
            .map(|index| format!("configured-machine-{index}"))
            .collect()
    }
    fn capability(&self, index: usize) -> node::Capability {
        self.capabilities[index].clone()
    }
    fn handover(&mut self, index: usize) -> Result<(), Error> {
        self.switches += 1;
        self.interrupt(index)
    }
    fn interrupt(&mut self, index: usize) -> Result<(), Error> {
        if !self.running[index] {
            return Err(Error::refused("never disrupt a process already offline"));
        }
        self.running[index] = false;
        self.crashes += 1;
        self.disrupted.push(index);
        Ok(())
    }
    fn running(&mut self, index: usize) -> Result<bool, Error> {
        Ok(self.running[index])
    }
    fn restart(&mut self, index: usize) -> Result<(), Error> {
        if self.running[index] {
            return Err(Error::refused("never start a duplicate instance"));
        }
        if self.fail_start {
            return Err(Error::refused("startup refused"));
        }
        self.running[index] = true;
        self.restarts += 1;
        Ok(())
    }
    fn ready(&mut self, _: usize) -> Result<bool, Error> {
        Ok(self.accepts)
    }
}

fn audit() -> (file::temporary::Folder, ProgramAudit) {
    let directory = crate::support::scratch("chaos-lifecycle");
    let audit = ProgramAudit::new("chaos-test", Some(audit_file::FileSink::new(&*directory)));
    (directory, audit)
}

#[test]
fn chaos_has_isolated_outages_with_healthy_intervals_and_prefers_rx_and_tx() {
    let (_directory, audit) = audit();
    let mut owned = Owned::new(6);
    owned.capabilities[0] = node::Capability::of(&[node::NodeRole::Operational]);
    owned.capabilities[1] = node::Capability::of(&[node::NodeRole::Monitoring]);
    owned.capabilities[2] =
        node::Capability::of(&[node::NodeRole::Monitoring, node::NodeRole::WorkProcessing]);
    owned.capabilities[4] = node::Capability::of(&[node::NodeRole::Sending]);
    owned.capabilities[5] = node::Capability::of(&[node::NodeRole::WorkProcessing]);
    let mut chaos = Chaos::seeded(Stress::Chaos, 0x584d_4950).expect("Chaos selected");
    let mut healthy_since = 0;
    for second in 0..=3600 {
        let before = owned.crashes;
        let recovering = chaos
            .states
            .iter()
            .any(|state| matches!(state, State::Starting { .. }));
        chaos.advance(&mut owned, Duration::from_secs(second), &audit);
        if owned.crashes != before {
            assert!((20..=40).contains(&(second - healthy_since)));
        }
        if recovering
            && chaos
                .states
                .iter()
                .all(|state| matches!(state, State::Online))
        {
            healthy_since = second;
        }
        assert!(owned.running[..3].iter().all(|running| *running));
        assert!(
            chaos
                .states
                .iter()
                .filter(|state| !matches!(state, State::Online))
                .count()
                <= 1
        );
    }
    assert!(owned.crashes > 0 && owned.restarts > 0);
    let wp = owned.disrupted.iter().filter(|index| **index == 5).count();
    assert!(wp > 0 && wp < owned.disrupted.len() / 3);
    assert!(chaos.failed.is_none());
    chaos
        .restore(&mut owned, &audit)
        .expect("restore work nodes");
    assert!(owned.running.iter().all(|running| *running));
}

#[test]
fn chaos_restarts_after_five_seconds_then_waits_for_healthy_recovery() {
    let (_directory, audit) = audit();
    let mut owned = Owned::new(1);
    let mut chaos = Chaos::seeded(Stress::Chaos, 1).expect("Chaos selected");
    let first = chaos.next;
    chaos.advance(&mut owned, first, &audit);
    assert_eq!(owned.crashes, 1);
    for second in 1..5 {
        chaos.advance(&mut owned, first + Duration::from_secs(second), &audit);
        assert_eq!(owned.restarts, 0);
    }
    chaos.advance(&mut owned, first + Duration::from_secs(5), &audit);
    assert_eq!(owned.restarts, 1);
}

#[test]
fn panic_can_interrupt_monitoring_but_chaos_with_only_monitors_cannot() {
    let (_directory, audit) = audit();
    let mut owned = Owned::new(1);
    owned.capabilities[0] = node::Capability::of(&[node::NodeRole::Monitoring]);
    let mut chaos = Chaos::seeded(Stress::Chaos, 1).expect("Chaos selected");
    for second in 0..60 {
        chaos.advance(&mut owned, Duration::from_secs(second), &audit);
    }
    assert_eq!(owned.crashes, 0);
    let mut panic = Chaos::seeded(Stress::Panic, 1).expect("Panic selected");
    panic.advance(&mut owned, Duration::from_secs(12), &audit);
    assert_eq!(owned.crashes, 1);
}

#[test]
fn chaos_alternates_storage_outages_and_never_takes_both_down() {
    let (_directory, audit) = audit();
    let mut owned = Owned::new(9);
    for capability in &mut owned.capabilities[..2] {
        *capability = node::Capability::of(&[node::NodeRole::Storage]);
    }
    let mut chaos = Chaos::seeded(Stress::Chaos, 0x584d_4950).expect("Chaos selected");
    for second in 0..=12000 {
        chaos.advance(&mut owned, Duration::from_secs(second), &audit);
        assert!(owned.running[..2].iter().any(|running| *running));
        assert!(owned.running.iter().filter(|running| !**running).count() <= 1);
    }
    let stores: Vec<usize> = owned
        .disrupted
        .iter()
        .copied()
        .filter(|index| *index < 2)
        .collect();
    assert!(stores.len() > 2);
    assert!(stores.windows(2).all(|pair| pair[0] != pair[1]));
    chaos
        .restore(&mut owned, &audit)
        .expect("restore work nodes");
}

#[test]
fn panic_crashes_overlap_and_restore_the_configured_nodes() {
    let (_directory, audit) = audit();
    let mut owned = Owned::new(5);
    let mut chaos =
        Chaos::seeded(Stress::Panic, 0x584d_4950).expect("Panic should own the controller");
    let mut together = 0;
    for second in 0..180 {
        chaos.advance(&mut owned, Duration::from_secs(second), &audit);
        together = together.max(owned.running.iter().filter(|running| !**running).count());
    }
    assert!(owned.crashes > 0);
    assert!(together >= 2, "outages should overlap");
    chaos
        .restore(&mut owned, &audit)
        .expect("every interrupted node should return");
    assert!(owned.running.iter().all(|running| *running));
    assert_eq!(owned.restarts, owned.crashes);
    assert!(chaos.failed.is_none());
}

#[test]
fn a_failed_restart_is_a_failure_not_an_expected_disruption() {
    let (_directory, audit) = audit();
    let mut owned = Owned::new(1);
    let mut chaos = Chaos::seeded(Stress::Chaos, 0x584d_4950).expect("the controller should exist");
    let first = chaos.next;
    chaos.advance(&mut owned, first, &audit);
    chaos.advance(&mut owned, first + Duration::from_secs(1), &audit);
    owned.fail_start = true;
    chaos.advance(&mut owned, first + Duration::from_secs(5), &audit);
    let mut snapshot = Snapshot::new();
    chaos.record(&mut snapshot, &crate::support::test_cluster().scope(), 0);
    assert!(
        chaos
            .failed
            .as_deref()
            .is_some_and(|said| said.contains("startup refused"))
    );
    assert!(chaos.restore(&mut owned, &audit).is_err());
}

#[test]
fn an_alive_process_must_accept_work_before_recovery_is_claimed() {
    let (_directory, audit) = audit();
    let mut owned = Owned::new(1);
    owned.accepts = false;
    let mut chaos = Chaos::seeded(Stress::Chaos, 0x584d_4950).expect("the controller should exist");
    let first = chaos.next;
    chaos.advance(&mut owned, first, &audit);
    chaos.ending = true;
    chaos.advance(&mut owned, first + Duration::from_secs(1), &audit);
    chaos.advance(&mut owned, first + Duration::from_secs(5), &audit);
    assert!(matches!(chaos.states[0], State::Starting { .. }));
    chaos.advance(&mut owned, first + Duration::from_secs(66), &audit);
    assert!(chaos.failed.is_some());
    assert!(chaos.restore(&mut owned, &audit).is_err());
    assert_eq!(
        owned.restarts, 1,
        "a running failed node must not get a duplicate"
    );
}

#[test]
fn a_startup_exit_is_retried_within_the_original_readiness_bound() {
    let (_directory, audit) = audit();
    let mut owned = Owned::new(1);
    owned.running[0] = false;
    let mut chaos = Chaos::seeded(Stress::Chaos, 1).expect("the controller should exist");
    let deadline = Duration::from_secs(60);
    chaos.states = vec![State::Starting { deadline }];
    chaos.ending = true;
    chaos.advance(&mut owned, Duration::from_secs(5), &audit);
    assert_eq!(owned.restarts, 1);
    assert!(matches!(chaos.states[0], State::Starting { deadline: bound } if bound == deadline));
    owned.running[0] = false;
    chaos.advance(&mut owned, deadline, &audit);
    assert_eq!(
        owned.restarts, 1,
        "the deadline must not be extended by retries"
    );
    assert!(chaos.failed.is_some());
}

#[test]
fn other_levels_do_not_disrupt_nodes_and_empty_rosters_do_not_panic() {
    for stress in [Stress::Normal, Stress::Brutal] {
        assert!(Chaos::new(stress).is_none());
    }
    let (_directory, audit) = audit();
    let mut owned = Owned::new(0);
    let mut chaos = Chaos::seeded(Stress::Chaos, 0x584d_4950).expect("the controller should exist");
    chaos.advance(&mut owned, Duration::from_secs(200), &audit);
    chaos
        .restore(&mut owned, &audit)
        .expect("nothing needs restoring");
}

#[test]
fn storage_drill_requires_readiness_and_separates_switches_by_a_minute() {
    let (_directory, audit) = audit();
    let mut owned = Owned::new(3);
    let mut test = Failover::default();
    let mut tick = |at, pair, owned: &mut Owned| {
        test.advance(owned, pair, Duration::from_secs(at), &audit);
    };
    tick(0, None, &mut owned);
    tick(31, Some((2, 1)), &mut owned);
    tick(60, None, &mut owned);
    tick(61, Some((2, 1)), &mut owned);
    owned.accepts = false;
    tick(121, Some((2, 1)), &mut owned);
    assert_eq!(owned.crashes, 0);
    owned.accepts = true;
    tick(122, Some((2, 1)), &mut owned);
    assert_eq!(owned.disrupted, [2]);
    tick(123, None, &mut owned);
    tick(124, None, &mut owned);
    assert!(!owned.running[2]);
    tick(125, None, &mut owned);
    tick(126, Some((1, 2)), &mut owned);
    tick(181, Some((1, 2)), &mut owned);
    assert_eq!(owned.crashes, 1);
    assert_eq!(owned.restarts, 1);
    tick(182, Some((1, 2)), &mut owned);
    assert_eq!(owned.disrupted, [2, 1]);
    tick(187, None, &mut owned);
    tick(189, None, &mut owned);
    tick(190, Some((2, 1)), &mut owned);
    assert_eq!(owned.restarts, 2);
    test.restore(&mut owned, &audit).expect("verified switch");
}

#[test]
fn storage_startup_exit_retries_before_the_next_switch() {
    let (_directory, audit) = audit();
    let mut owned = Owned::new(2);
    owned.accepts = true;
    let mut drill = Failover::default();
    let mut tick = |at, pair, owned: &mut Owned| {
        drill.advance(owned, pair, Duration::from_secs(at), &audit);
    };
    tick(0, Some((0, 1)), &mut owned);
    tick(60, Some((0, 1)), &mut owned);
    tick(61, None, &mut owned);
    tick(63, None, &mut owned);
    owned.accepts = false;
    tick(64, None, &mut owned);
    owned.running[0] = false;
    tick(65, None, &mut owned);
    assert_eq!(owned.restarts, 2);
    owned.accepts = true;
    tick(69, None, &mut owned);
    tick(70, Some((1, 0)), &mut owned);
    tick(119, Some((1, 0)), &mut owned);
    assert_eq!(owned.disrupted, [0]);
    tick(120, Some((1, 0)), &mut owned);
    assert_eq!(owned.disrupted, [0, 1]);
}

#[test]
fn slow_publications_defer_the_switch_without_resetting_the_healthy_minute() {
    let (_directory, audit) = audit();
    let mut owned = Owned::new(2);
    owned.accepts = true;
    let mut drill = Failover::default();
    let mut sample = |now, age, owned: &mut Owned| {
        drill.sample(
            owned,
            Some((0, 1)),
            Duration::from_secs(age),
            Duration::from_secs(now),
            &audit,
        );
    };
    sample(0, 0, &mut owned);
    sample(45, 45, &mut owned);
    sample(60, 60, &mut owned);
    assert_eq!(owned.crashes, 0);
    sample(65, 0, &mut owned);
    assert_eq!(owned.disrupted, [0]);
    sample(66, 1, &mut owned);
    sample(98, 33, &mut owned);
    assert_eq!(owned.restarts, 1);
}
