//! Interrupt only the services this test started. Keep the independent senders,
//! receivers and Operations reader alive to witness recovery.
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use node::NodeRole;
use observe::topology::StorageStanding::{Primary, Standby};
use runtime::plane::gather::{Gathered, Gatherer};
use xmip_core_test_system_test::carried::{Carried, LOST, traffic::Traffic};
use xmip_core_test_system_test::chaos::{Chaos, Drill, Targets};
use xmip_core_test_system_test::served::Served;
use xmip_core_test_system_test::{Stress, process_audit};

type Instances = BTreeMap<String, String>;

fn checkpoints(watch: &Gatherer, traffic: &Carried, completed: bool) -> Instances {
    let deadline = Instant::now() + LOST;
    let mut view = watch.gathered();
    loop {
        let mut found = Instances::new();
        let mut missing = Vec::new();
        for (process, key, waits) in traffic.business_keys() {
            let state = if waits && !completed {
                "waiting"
            } else {
                "completed"
            };
            let mut matching = view
                .snapshot
                .work_process_instances()
                .filter(|group| group.work_process == process)
                .flat_map(|group| &group.instances)
                .filter(|one| one.correlations.iter().any(|pair| pair[1] == key));
            if let Some(row) = matching.next() {
                assert!(
                    matching.all(|other| other.instance == row.instance),
                    "multiple {process} instances for {key}"
                );
                if row.state == state {
                    assert!(
                        !row.instance.is_empty(),
                        "missing initiating Journey for {key}"
                    );
                    found.insert(process.to_owned(), row.instance.clone());
                    continue;
                }
            }
            missing.push((process, key, state));
        }
        if missing.is_empty() {
            assert_eq!(found.len(), 9);
            return found;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(
            !left.is_zero(),
            "missing checkpoints {missing:?}, visible {found:?}"
        );
        view = watch.wait(view.revision, left);
    }
}

fn storage(view: &Gathered) -> Option<(String, String)> {
    let role = |standing| {
        view.topology
            .nodes
            .iter()
            .find(|node| node.standing == Some(standing) && node.state == observe::Health::Fine)
            .and_then(|node| node.id.strip_prefix("node/"))
            .map(str::to_owned)
    };
    Some((role(Primary)?, role(Standby)?))
}

fn pair(watch: &Gatherer, successor: Option<&str>) -> (String, String) {
    let deadline = Instant::now() + LOST;
    let mut view = watch.gathered();
    loop {
        if let Some(pair) = storage(&view)
            && successor.is_none_or(|next| pair.0 == next)
        {
            return pair;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(
            !left.is_zero(),
            "no healthy Storage pair, expected primary {successor:?}"
        );
        view = watch.wait(view.revision, left);
    }
}

fn restart(services: &mut Served, indices: &[usize], watch: &Gatherer, successor: Option<&str>) {
    let deadline = Instant::now() + LOST;
    for &index in indices {
        services.interrupt(index).expect("interrupt owned child");
    }
    let mut view = watch.gathered();
    while indices
        .iter()
        .any(|&i| services.running(i).expect("child status"))
    {
        assert!(Instant::now() < deadline, "test nodes still running");
        view = watch.wait(view.revision, Duration::from_millis(100));
    }
    if let Some(next) = successor {
        let id = format!("node/{next}");
        while !view
            .topology
            .nodes
            .iter()
            .any(|node| node.id == id && node.standing == Some(Primary))
        {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(
                !left.is_zero(),
                "no election for {next}, last pair {:?}",
                storage(&view)
            );
            view = watch.wait(view.revision, left);
        }
        println!("{next} elected while the previous primary was down");
    }
    for &index in indices {
        services.restart(index).expect("restart on original data");
    }
    let mut starting = indices.to_vec();
    loop {
        starting.retain(|&index| {
            if !services.running(index).expect("status after restart") {
                services
                    .restart(index)
                    .expect("retry startup after dependency returns");
                return true;
            }
            !services.ready(index).expect("readiness")
        });
        if starting.is_empty() {
            return;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "starting {starting:?}");
        view = watch.wait(view.revision, left.min(Duration::from_secs(1)));
    }
}

pub(super) fn exercise(services: &mut Served, traffic: &mut Carried, watch: &Gatherer, root: &str) {
    let names = services.names();
    let all: Vec<_> = (0..names.len()).collect();
    let stores = all
        .iter()
        .filter(|&&i| services.capability(i).roles().contains(&NodeRole::Storage))
        .count();
    let worker = all
        .iter()
        .copied()
        .find(|&i| {
            services
                .capability(i)
                .roles()
                .contains(&NodeRole::WorkProcessing)
        })
        .expect("configured worker");
    for fault in ["worker", "primary", "blackout"] {
        if fault == "primary" && stores == 1 {
            println!("Single store uses local ownership. Blackout covers its restart.");
            continue;
        }
        traffic.round(
            root,
            &mut observe::Snapshot::new(),
            observe::now_unix_nanos(),
        );
        let before = checkpoints(watch, traffic, false);
        println!("{fault} with {} checkpointed cases", before.len());
        match fault {
            "worker" => restart(services, &[worker], watch, None),
            "primary" => {
                let (old, next) = pair(watch, None);
                let index = names.iter().position(|name| name == &old).expect("primary");
                restart(services, &[index], watch, Some(&next));
                let roles = pair(watch, Some(&next));
                assert_eq!(roles.1, old);
                println!("Confirmed {old} handed over to {next}");
            }
            _ => restart(services, &all, watch, None),
        }
        traffic.settle(root, || watch.gathered().snapshot.clone());
        println!("{fault} {}", traffic.words());
        traffic.verify_delivery().expect("recovered deliveries");
        assert_eq!(before, checkpoints(watch, traffic, true), "{fault}");
    }
}

pub(super) fn sustain(
    services: Served,
    traffic: Carried,
    watch: &Gatherer,
    root: &str,
    duration: Duration,
) -> (Served, Carried) {
    let baseline: InstancesCount = counts(&traffic);
    let audit = process_audit::program("business-recovery");
    let drill = Drill::start(
        services,
        audit,
        Chaos::new(Stress::Chaos),
        xmip_core_test_system_test::Budget::new(Some(duration), 1.0),
    );
    let producer = Traffic::start(traffic, root, Stress::Normal);
    let deadline = Instant::now() + duration;
    let mut view = watch.gathered();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        drill.observe(Some(&view.topology));
        view = watch.wait(view.revision, left);
    }
    let mut traffic = producer.finish().expect("traffic producer");
    let (services, restored) = drill.finish().expect("lifecycle worker");
    restored.expect("all interrupted nodes recovered");
    traffic.settle(root, || watch.gathered().snapshot.clone());
    let after = counts(&traffic);
    println!("Sustained {duration:?} {} {after:?}", traffic.words());
    if let Err(problem) = traffic.verify_delivery() {
        eprintln!("Receiver discrepancy before Ledger verification: {problem}");
    }
    for (name, count) in baseline {
        assert!(after[&name] > count, "no progress for {name}");
    }
    (services, traffic)
}

type InstancesCount = BTreeMap<String, u64>;
fn counts(traffic: &Carried) -> InstancesCount {
    traffic
        .business_receipts()
        .map(|(name, count)| (name.to_owned(), count))
        .collect()
}
