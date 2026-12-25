//! A finite run through real services and external senders and receivers.
//! Run once per selected configuration in a fresh System Test area.

#[path = "business/handovers.rs"]
mod handovers;
#[cfg(test)]
#[path = "business/ledger.rs"]
mod ledger;
#[cfg(test)]
#[path = "business/recovery.rs"]
mod recovery;

use std::path::Path;
use xmip_core_test_system_test::carried::Carried;
use xmip_core_test_system_test::external::Externals;
use xmip_core_test_system_test::served::Served;
use xmip_core_test_system_test::{Roster, environment, reference_environment};

#[test]
fn business_receipts() {
    reference_environment::select().expect("select a test cluster");
    let cluster = reference_environment::naming().short_name;
    let roster = Roster::of_cluster(reference_environment::source()).expect("cluster roster");
    let service = environment::service().expect("XMIP_SYSTEM_TEST_SERVICE");
    let area = environment::publish_area().join("business-live");
    std::fs::create_dir(&area).expect("use a fresh test area");
    provision::Issuer::kept_or_made(
        &environment::authority(),
        "Xmip System Tests test authority",
        observe::now_unix_nanos() / 1_000_000_000,
        3600,
    )
    .expect("test authority");
    let (mut served, nodes) =
        Served::start((&cluster, &roster), &roster.names(), (&area, &service)).expect("real nodes");
    let arrived = Carried::arrivals();
    let far = Externals::start(
        Path::new(env!("CARGO_BIN_EXE_xmip-system-test-external")),
        (&cluster, &area),
        &served.bindings,
        &arrived,
    )
    .expect("external machines");
    let mut traffic = Carried::through(&served.bindings, arrived, far).expect("traffic");
    let root = format!("xmip:///{cluster}");
    let recovery = std::env::var("XMIP_SYSTEM_TEST_RECOVERY_SECONDS").ok();
    if let Some(seconds) = recovery {
        let duration = std::time::Duration::from_secs(seconds.parse().expect("seconds"));
        let watch = xmip_core_test_system_test::real::gathered(&nodes, &roster, &root)
            .expect("live Operations publications");
        recovery::exercise(&mut served, &mut traffic, &watch, &root);
        let (services, mut carried) = recovery::sustain(served, traffic, &watch, &root, duration);
        let mut discrepancies = ledger::check(&area, &services, &carried, &watch);
        drop(watch);
        services.stop();
        let verdict = carried.verify_receipts(&root);
        carried.end().expect("stop external machines");
        if let Err(problem) = verdict {
            discrepancies.push(problem.to_string());
        }
        assert!(discrepancies.is_empty(), "{}", discrepancies.join("\n"));
        return;
    }
    for _ in 0..2 {
        traffic.round(
            &root,
            &mut observe::Snapshot::new(),
            observe::now_unix_nanos(),
        );
        traffic.settle(&root, observe::Snapshot::new);
        if traffic.verify_delivery().is_err() {
            break;
        }
    }
    let watch = xmip_core_test_system_test::real::gathered(&nodes, &roster, &root)
        .expect("live Operations publications");
    let measured = handovers::check(&watch);
    drop(watch);
    let receipts: std::collections::BTreeMap<_, _> = traffic
        .business_receipts()
        .map(|(name, count)| (name.to_owned(), count))
        .collect();
    println!("{cluster} {} {receipts:?}", traffic.words());
    served.stop();
    let verdict = traffic.verify_receipts(&root);
    traffic.end().expect("stop external machines");
    verdict.expect("all routed Streams delivered whole");
    measured.expect("Topology handovers");
    assert_eq!(receipts.len(), 9);
    assert!(receipts.values().all(|count| *count == 2));
}
