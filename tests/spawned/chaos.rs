//! The random controller crashes and restores actual child processes it owns.

use audit_file::FileSink;
use std::time::{Duration, Instant};
use xaudit::program_audit::ProgramAudit;
use xmip_core_test_system_test::chaos::{Chaos, Targets};
use xmip_core_test_system_test::{Cluster, Roster, Stress};

use crate::{alone, node_binary, scratch};

#[test]
fn chaos_crashes_owned_processes_and_restores_fresh_heartbeats_before_cleanup() {
    let _alone = alone();
    let directory = scratch("chaos-processes");
    let mut orders = crate::nodes::orders(Stress::Normal, 2, 0);
    let declared = orders
        .names()
        .iter()
        .map(|name| format!("{name}=receiving+work-processing+sending"))
        .collect::<Vec<_>>()
        .join(",");
    orders.roster = Roster::parse(&declared).expect("configured message roles");
    let mut cluster = Cluster::spawn(
        node_binary(),
        &orders,
        &directory.join("shared"),
        &directory.join("snapshots"),
    )
    .expect("owned nodes start");
    let audit = ProgramAudit::new(
        "chaos-processes",
        Some(FileSink::new(directory.join("audit"))),
    );
    // A seed whose first crash comes after 20 seconds, the shortest there is.
    // The seed before it drew 40, the longest, and the group stood at its minute.
    let mut chaos = Chaos::seeded(Stress::Chaos, 0x584d_4973).expect("Chaos selected");
    let began = Instant::now();
    let mut outage = false;
    while !outage && began.elapsed() < Duration::from_secs(45) {
        chaos.tick(&mut cluster, &audit);
        cluster.tick();
        outage = cluster.alive() < 2;
    }
    let recovered = chaos.restore(&mut cluster, &audit);
    assert!(
        outage,
        "an actual child process exited after the injected crash"
    );
    recovered.expect("interrupted children recover before delivery settles");
    assert!(cluster.restarts() > 0);
    assert_eq!(cluster.alive(), 2);
    for index in 0..2 {
        assert!(Targets::ready(&mut cluster, index).expect("read fresh heartbeat"));
    }
    cluster.stop();
    assert_eq!(cluster.alive(), 0, "cleanup leaves no owned child behind");
}
