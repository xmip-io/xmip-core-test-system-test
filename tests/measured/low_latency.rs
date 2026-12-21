//! `LowLatency` held to its budgets: a pair's health is its measured p99
//! against a budget under a second, so these are timing tests, run alone
//! (rust-style.md section 5c). Under a landing's parallel suite the file
//! pair went Holding for the load alone (2026-11-08); alone, loopback beats
//! every budget, and `file`, which never spikes, stays green while the
//! others spike. What the spikes do to the rollup, whatever the load, is
//! `low_latency`'s own tests'.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use observe::{Health, Snapshot};
use xmip_core_test_system_test::{
    FileRoundTrip, HeavyPayload, LowLatency, RoundTrip, Stress, TcpRoundTrip, UdpRoundTrip,
    cluster_root,
};

use super::scratch;

/// The scope a `LowLatency` publishes under, and its leaves.
fn scope(path: &str) -> String {
    format!("{}/{path}", cluster_root())
}

/// The three transports the tests judge: file never spikes, and one of the
/// others must.
fn sample(dir: &Path) -> Vec<Box<dyn RoundTrip>> {
    vec![
        Box::new(FileRoundTrip::new(dir)),
        Box::new(TcpRoundTrip),
        Box::new(UdpRoundTrip),
    ]
}

/// `rounds` ticks of `exercise`, and the last snapshot.
fn ticked(exercise: &mut LowLatency, rounds: u64) -> Snapshot {
    let mut snapshot = exercise.tick();
    for _ in 1..rounds {
        snapshot = exercise.tick();
    }
    snapshot
}

#[test]
fn a_clean_run_stays_within_budget_and_is_green() {
    let dir = scratch("low-latency-clean");
    let mut exercise = LowLatency::new(scope("low-latency"), &dir).over(sample(&dir));
    let snapshot = ticked(&mut exercise, 16);
    assert_eq!(
        snapshot.worst(&scope("low-latency")),
        Some(Health::Fine),
        "loopback beats every budget with no spikes"
    );
}

/// No latency switch (open problem 256; the owner, 2026-12-02: *What if
/// we would have a switch, like Allow Large Message. Such a switch would
/// allow large messages*): with large traffic beside it — a `HeavyPayload`
/// carrying sixteen MiB at a time over file and TCP, on a thread of its
/// own, the whole while — `LowLatency` still holds every budget.
#[test]
fn a_clean_run_holds_its_budget_with_large_traffic_beside_it() {
    const LARGE: usize = 16 * 1024 * 1024;
    let dir = scratch("low-latency-beside");
    let beside = scratch("low-latency-large");
    let done = AtomicBool::new(false);
    let (snapshot, carried) = std::thread::scope(|threads| {
        let heavy = threads.spawn(|| {
            let transports: Vec<Box<dyn RoundTrip>> = vec![
                Box::new(FileRoundTrip::new(&beside)),
                Box::new(TcpRoundTrip),
            ];
            let mut load = HeavyPayload::new(scope("heavy-payload"), &beside)
                .over(transports)
                .with_bytes(LARGE)
                .pairs_per_round(1);
            // One load at least, begun as the low-latency ticks begin, and
            // one after another until they end.
            let mut rounds = 0u64;
            loop {
                load.tick();
                rounds += 1;
                if done.load(Ordering::Acquire) {
                    break rounds;
                }
            }
        });
        let mut exercise = LowLatency::new(scope("low-latency"), &dir).over(sample(&dir));
        let snapshot = ticked(&mut exercise, 16);
        done.store(true, Ordering::Release);
        let carried = heavy
            .join()
            .unwrap_or_else(|payload| std::panic::resume_unwind(payload));
        (snapshot, carried)
    });
    assert!(carried > 0, "large traffic ran beside it");
    assert_eq!(
        snapshot.worst(&scope("low-latency")),
        Some(Health::Fine),
        "every budget held beside {carried} large loads"
    );
}

#[test]
fn file_stays_within_its_budget_while_the_others_spike() {
    for (stress, rounds) in [
        (Stress::Normal, 81),
        (Stress::Chaos, Stress::Chaos.rounds()),
    ] {
        let dir = scratch("low-latency-file");
        let mut exercise = LowLatency::new(scope("low-latency"), &dir)
            .over(sample(&dir))
            .at(stress);
        let snapshot = ticked(&mut exercise, rounds);
        assert_eq!(
            snapshot.worst(&scope("low-latency/file")),
            Some(Health::Fine),
            "file is left fast at {stress:?}"
        );
    }
}
