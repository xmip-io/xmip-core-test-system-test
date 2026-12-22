//! The far ends outside the cluster, each a process of its own, as a run of
//! nodes started as `xmip-service` starts them (ADR-0028, amendments
//! 2026-11-22 and 2026-12-08): every far end the Reference Environment
//! names in `[environment.far_ends]` started behind its firewall, the sender
//! its opening names dropping into a Receive Location and every other one
//! refused there, the receiver its opening names taking what a Send Port
//! delivers and telling of it and every other one refusing it, and every one
//! ended with its input. The test plays the node, copying what was dropped
//! to where it delivers it.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use configure::placed::{Placed, Placement};
use xaudit::audit_store;
use xfirewall::{Direction, Place};
use xmip_core_test_system_test::carried::{Binding, Carried, Spot};
use xmip_core_test_system_test::external::{Externals, named, program};
use xmip_core_test_system_test::reference_environment::{self, CLUSTER};

/// The far ends' program cargo built for this program.
fn external_binary() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_xmip-system-test-external"))
}

/// The node the Reference Environment's firewall opens at `path`,
/// `direction` as the node meets it: where a Location there is placed.
#[expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a firewall that does not read, or opens nothing where the test places a \
              Location, fails the test"
)]
fn opened_at(direction: Direction, path: &str) -> String {
    let firewall = reference_environment::firewall().expect("the firewall should read");
    let place = Place::Path(path.to_string());
    firewall
        .openings()
        .iter()
        .find(|one| one.direction == direction && one.place == place)
        .map_or_else(
            || panic!("the firewall opens nothing at {path}"),
            |one| one.node().to_string(),
        )
}

/// Party-A's sales orders: the Receive Location dropped into at `dropping`
/// and the Send Port to the ERP delivering at `out`, each placed on the node
/// the firewall opens at its path.
fn sales_orders(dropping: &Path, out: &Path) -> [Binding; 2] {
    let bound = |placed, name: &str, (direction, path), folder: &Path| Binding {
        placement: Placement {
            placed,
            application: "Order to cash".to_string(),
            name: name.to_string(),
            node: opened_at(direction, path),
            port: None,
        },
        spot: Spot::Folder(folder.to_path_buf()),
    };
    [
        bound(
            Placed::Receive,
            "Sales orders from Party-A",
            (Direction::Inbound, "sales-orders-from-party-a"),
            dropping,
        ),
        bound(
            Placed::Send,
            "Sales orders to ERP",
            (Direction::Outbound, "sales-orders-to-erp"),
            out,
        ),
    ]
}

#[test]
fn each_far_end_is_a_process_behind_the_firewall_through_its_openings_alone() {
    let _alone = super::alone();
    let base = super::scratch("external");
    let cluster = configure::fixture::test_cluster();
    let (dropping, out) = (base.join("drop"), base.join("out"));
    std::fs::create_dir_all(&dropping).expect("the Receive Location's folder should be made");
    let bindings = sales_orders(&dropping, &out);
    let [receiving, sending] = bindings.each_ref().map(|one| one.placement.node.as_str());
    let port = bindings[1].placement.name.as_str();
    let arrived = Carried::arrivals();
    let (mut far, judged) = Externals::start(
        external_binary(),
        (&cluster.name, &base),
        &bindings,
        &arrived,
    )
    .expect("every far end should start");
    let [
        Binding {
            spot: Spot::Folder(taken_into),
            ..
        },
    ] = judged.as_slice()
    else {
        panic!(
            "the Send Port judged at its receiver's folder: {}",
            judged.len()
        );
    };

    // The sender the Location's opening names drops into it.
    let document = b"UNA:+.? 'UNB+UNOC:3+PARTY-A:ZZZ+SYSTEM-TEST:ZZZ'";
    let to = dropping.display().to_string();
    let (sender, at) = far
        .dropped(&bindings[0].placement, document, (&to, "orders-0.edi"))
        .expect("the document should be dropped");
    assert!(at <= Instant::now(), "dropped before it answered");
    assert_eq!(sender, "EXTTX1", "the sender Party-A's opening names");
    assert_eq!(
        std::fs::read(dropping.join("orders-0.edi")).expect("the document should be dropped whole"),
        document
    );

    // The drill tries pairs with no opening between their machines.
    let firewall = reference_environment::firewall().expect("firewall");
    let ends = named(CLUSTER).expect("far ends");
    let blocked = |from: &str, to: &str| {
        !firewall
            .openings()
            .iter()
            .any(|rule| rule.from == from && rule.to == to)
    };
    let refused = far.refused_inbound(&[&bindings[0]]);
    let tried: Vec<&str> = refused.iter().map(|(by, _)| by.as_str()).collect();
    let expected: Vec<_> = ends
        .senders
        .iter()
        .map(String::as_str)
        .filter(|by| blocked(by, receiving))
        .collect();
    assert_eq!(tried, expected);
    for (by, binding) in refused {
        let trial = far.tried(&by, binding);
        let words = trial.refused.unwrap_or_else(|problem| panic!("{problem}"));
        assert!(words.contains("REFUSED by the firewall"), "{words}");
        assert!(
            !dropping
                .join(format!("refused-{by}-{receiving}.edi"))
                .exists()
        );
    }

    // Delivered at the Send Port's folder: its receiver takes it and tells.
    std::fs::copy(dropping.join("orders-0.edi"), out.join("orders-0.edi"))
        .expect("the document should be delivered");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let told = arrived
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .find(|(name, _)| name == "orders-0.edi")
            .map(|(_, at)| at.clone());
        if let Some(at_port) = told {
            assert_eq!(at_port, port);
            break;
        }
        assert!(Instant::now() < deadline, "the receiver never told of it");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        taken_into.join("orders-0.edi").is_file(),
        "into the receiver's folder"
    );
    assert!(
        !out.join("orders-0.edi").exists(),
        "taken off the Send Port's folder"
    );
    assert_eq!(far.receiver_of(port), Some("EXTRX3"), "the ERP's opening");

    // Check the corresponding blocked outbound pairs.
    let outbound = far.refused_outbound();
    let tried: Vec<(&str, &str)> = outbound
        .iter()
        .map(|trial| (trial.from.as_str(), trial.to.as_str()))
        .collect();
    let expected: Vec<_> = ends
        .receivers
        .iter()
        .map(String::as_str)
        .filter(|to| blocked(sending, to))
        .map(|to| (sending, to))
        .collect();
    assert_eq!(tried, expected);
    for trial in &outbound {
        let words = trial
            .refused
            .as_ref()
            .unwrap_or_else(|problem| panic!("{problem}"));
        assert!(words.contains("REFUSED by the firewall"), "{words}");
    }
    let words = far.words();
    for carried in ["EXTTX1 sent 1", "EXTTX2 sent 0", "EXTRX3 received 1"] {
        assert!(words.contains(carried), "{words}");
    }
    // Every far end ends with its input, waited for: none left running.
    far.end().expect("every far end should end");
}
/// A far end says where its start went: its start record what declaring
/// itself took, its stop record how long it was from its first line to its
/// start on the disk, each in milliseconds.
#[test]
fn a_far_end_says_in_its_audit_where_its_start_went() {
    let _alone = super::alone();
    let base = super::scratch("external-start");
    let audit = base.join("audit");
    let name = named(CLUSTER)
        .expect("the cluster file's far ends should be named")
        .senders[0]
        .clone();
    let mut far = Command::new(external_binary())
        .args(["--name", &name, "--sender"])
        .env(audit_store::DIRECTORY_VARIABLE, &audit)
        .env(runtime::declared::DIRECTORY_VARIABLE, base.join("process"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the far end should start");
    let mut said = String::new();
    BufReader::new(far.stdout.take().expect("its output should be piped"))
        .read_line(&mut said)
        .expect("its first line should be read");
    assert_eq!(said.trim_end(), program::READY);
    drop(far.stdin.take());
    assert!(far.wait().expect("the far end should end").success());

    let mut records = Vec::new();
    audit_store::each(&audit.join(audit_store::FILE_NAME), |entry| {
        records.push((entry.action.clone(), entry.properties.clone()));
    })
    .expect("its audit should be read");
    let took = |action: &str, property: &str| -> f64 {
        let (_, properties) = records
            .iter()
            .find(|(said, _)| said == action)
            .unwrap_or_else(|| panic!("no {action} record in {records:?}"));
        properties[property]
            .parse()
            .expect("the property should be milliseconds")
    };
    let (declared, started) = (took("start", "declared_ms"), took("stop", "started_ms"));
    assert!(
        declared > 0.0 && declared <= started,
        "{declared} of {started}"
    );
}

/// A far end that ends before it says it is ready is refused at once, the
/// refusal naming how it exited and what it last said: the receiver the
/// Send Port's opening names, whose folder cannot be made; every other
/// receiver refuses the port and never makes it.
#[test]
fn a_far_end_that_ends_unready_is_refused_naming_its_last_words() {
    let _alone = super::alone();
    let base = super::scratch("external-unready");
    let cluster = configure::fixture::test_cluster();
    let blocker = base.join("a-file");
    std::fs::write(&blocker, b"not a folder").expect("the blocker should be written");
    let bindings = [Binding {
        placement: Placement {
            placed: Placed::Send,
            application: "Order to cash".to_string(),
            name: "Sales orders to ERP".to_string(),
            node: opened_at(Direction::Outbound, "sales-orders-to-erp"),
            port: None,
        },
        spot: Spot::Folder(blocker.join("out")),
    }];

    let Err(refused) = Externals::start(
        external_binary(),
        (&cluster.name, &base),
        &bindings,
        &Carried::arrivals(),
    ) else {
        panic!("a receiver that cannot watch its Send Port's folder was taken");
    };
    let refused = refused.to_string();

    let receiver = "EXTRX3";
    let ended = format!("REFUSED: the far end {receiver} ended before it said it is ready, ");
    assert!(refused.starts_with(&ended), "{refused}");
    let words = format!("its last words: external {receiver}: ");
    assert!(refused.contains(&words), "{refused}");
}
