//! Ask the test cluster's Ledger through its configured mutual TLS connection.
//! Only a client slice of this run may be used. Never open a database directly.
use std::path::Path;
use std::time::Instant;

use journey::JourneyState;
use persist::storage::{Ask, Query, Span, XmipStorage};
use runtime::linked::Linked;
use runtime::plane::gather::Gatherer;
use runtime::storage::{self, Planned};
use runtime::tuning::Tuning;
use xmip_core_test_system_test::carried::{Carried, LOST};
use xmip_core_test_system_test::served::Served;

pub(super) fn check(
    area: &Path,
    services: &Served,
    traffic: &Carried,
    watch: &Gatherer,
) -> Vec<String> {
    let mut discrepancies = Vec::new();
    let worker = services
        .bindings
        .iter()
        .find(|at| at.placement.placed == configure::placed::Placed::Process)
        .expect("placed business process");
    let name = &worker.placement.node;
    let path = area.join("served").join(name).join(format!("{name}.xmip"));
    let file = path.to_str().expect("node configuration path");
    let (document, _, _) = runtime::start::read(file).expect("signed test slice");
    let linked = Linked::default();
    let plan = storage::plan(&document, file, &linked).expect("Storage plan");
    assert!(
        matches!(plan, Planned::Reaching { .. }),
        "expected a test client"
    );
    let connection = plan.open(&linked, &Tuning::default()).expect("test Ledger");
    let ledger = connection.storage().as_ref();
    drained(ledger, watch);
    let mut sends = 0;
    for (name, count) in traffic.expected_ports() {
        let ids = ledger
            .query(&Query {
                ask: Ask::MessagesAtSendPort {
                    send_port: name.to_owned(),
                    state: JourneyState::Completed.word().to_owned(),
                },
                most: u32::try_from(count + 1).expect("bounded verification run"),
                newest_first: false,
            })
            .expect("completed Send Journeys");
        let observed = ids.len() as u64;
        if observed != count {
            discrepancies.push(difference(name, "Send Journeys", count, observed));
        }
        sends += observed;
    }
    println!("Observed {sends} completed Send Journeys across all configured ports");
    let mut total = 0;
    for (name, count) in traffic.business_receipts() {
        let ids = ledger
            .query(&Query {
                ask: Ask::InstancesOf {
                    work_process: name.to_owned(),
                },
                most: u32::try_from(count + 1).expect("bounded verification run"),
                newest_first: false,
            })
            .expect("instances in the Ledger");
        let observed = ids.len() as u64;
        if observed != count {
            discrepancies.push(difference(name, "Instances", count, observed));
        }
        for id in ids {
            let record = ledger
                .read_instance(id)
                .expect("checkpoint read")
                .expect("checkpoint");
            let instance: process::Instance = process::form::read(&record.body).expect("instance");
            if instance.state() == process::State::Completed {
                total += 1;
            } else {
                discrepancies.push(format!("{name} {id} is {:?}", instance.state()));
            }
        }
    }
    println!("Verified {total} completed business Instances in the Ledger");
    discrepancies
}

// Each bounded index query stops at the first surplus record.
fn difference(name: &str, kind: &str, expected: u64, observed: u64) -> String {
    let qualifier = if observed > expected { "at least " } else { "" };
    format!("{name} expected {expected} {kind}, found {qualifier}{observed}")
}

fn drained(ledger: &dyn XmipStorage, watch: &Gatherer) {
    use JourneyState::{Active, Completed, Dismissed, Failed, Recovering, Suspended, Waiting};
    let deadline = Instant::now() + LOST;
    loop {
        let revision = watch.gathered().revision;
        let mut unfinished = Vec::new();
        for state in [
            Active, Waiting, Suspended, Recovering, Failed, Dismissed, Completed,
        ] {
            let observed = ledger
                .query(&Query {
                    ask: Ask::MessagesInState {
                        state: state.word().into(),
                        updated: Span::ALL,
                    },
                    most: 1,
                    newest_first: false,
                })
                .expect("Journey state index");
            if state == Completed {
                assert!(!observed.is_empty(), "Ledger exposes no completed Journeys");
            } else if let Some(id) = observed.first() {
                unfinished.push((state, *id));
            }
        }
        if unfinished.is_empty() {
            println!("No active, waiting, suspended, recovering, failed or dismissed Journeys");
            return;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "unfinished Journeys {unfinished:?}");
        drop(watch.wait(revision, left));
    }
}
