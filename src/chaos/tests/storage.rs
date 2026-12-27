use super::*;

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
fn a_planned_stop_past_its_limit_is_killed_brought_back_and_still_a_failure() {
    let (_directory, audit) = audit();
    let mut owned = Owned::new(2);
    owned.lingers = true;
    let mut drill = Failover::default();
    let mut tick = |at, pair, owned: &mut Owned| {
        drill.advance(owned, pair, Duration::from_secs(at), &audit);
    };
    tick(0, Some((0, 1)), &mut owned);
    tick(60, Some((0, 1)), &mut owned);
    tick(89, None, &mut owned);
    assert_eq!((owned.switches, owned.crashes), (1, 0), "within its limit");
    tick(90, None, &mut owned);
    assert_eq!(owned.disrupted, [0], "killed at it");
    tick(91, None, &mut owned);
    tick(92, None, &mut owned);
    assert_eq!(owned.restarts, 1, "and brought back");
    tick(93, None, &mut owned);
    tick(94, Some((1, 0)), &mut owned);
    let failure = drill
        .restore(&mut owned, &audit)
        .expect_err("a stop past its limit is a failure to the end");
    assert!(failure.to_string().contains("did not stop in order"));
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
