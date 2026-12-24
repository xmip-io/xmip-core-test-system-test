//! Carried over two folders of its own: one Receive Location it drops into
//! and the Send Ports a file can arrive at, each judged as the roll judges
//! it (ADR-0028, amendment 2026-11-11). Nothing here runs a node: the test
//! is the node, copying what was dropped to where it delivers it.

use std::path::{Path, PathBuf};

use configure::placed::{Placed, Placement};
use observe::{Health, HealthRecord, Snapshot, now_unix_nanos};
use xcore::lock::Locked;

use super::*;
use crate::support::{scratch, test_cluster};

/// `name` of the shipped cluster's order to cash Application placed on
/// `node`, `placed`, over the folder `folder`.
fn bound(placed: Placed, name: &str, node: &str, folder: PathBuf) -> Binding {
    Binding {
        placement: Placement {
            placed,
            application: "Order to cash".to_string(),
            name: name.to_string(),
            node: node.to_string(),
            port: None,
        },
        spot: Spot::Folder(folder),
    }
}

fn folder(binding: &Binding) -> &Path {
    match &binding.spot {
        Spot::Folder(folder) => folder,
        Spot::Listening(_) => panic!("a folder"),
    }
}

/// The file the round numbered `number` dropped into `drop`.
fn dropped(drop: &Binding, number: u64) -> String {
    let ending = format!("-{number}.edi");
    std::fs::read_dir(folder(drop))
        .expect("the drop")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .find(|name| name.ends_with(&ending))
        .unwrap_or_else(|| panic!("nothing ending {ending} dropped"))
}

/// `name` delivered by the test, the node it plays, from `drop` to `port`,
/// and told of by the folder's watch.
fn delivered(name: &str, (drop, port): (&Binding, &Binding), arrived: &Arrived) {
    std::fs::copy(folder(drop).join(name), folder(port).join(name)).expect("delivered");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !arrived
        .files
        .locked()
        .contains_key(&(name.to_owned(), port.placement.name.clone()))
    {
        assert!(Instant::now() < deadline, "{name} was never told of");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The verdict at `scope`, which must be there and say something.
fn verdict(snapshot: &Snapshot, scope: &str) -> HealthRecord {
    let record = snapshot
        .health(scope)
        .into_iter()
        .find(|record| record.scope == scope)
        .unwrap_or_else(|| panic!("no verdict at {scope}"));
    assert!(!record.evidence.is_empty(), "a verdict says what it judged");
    record
}

#[test]
fn a_stalled_location_bounds_its_real_pending_files() {
    let base = scratch("carried-bounded-load");
    let drop = bound(
        Placed::Receive,
        "Sales orders from Party-A",
        "receiver",
        base.to_path_buf(),
    );
    let mut carried =
        Carried::new(std::slice::from_ref(&drop), Carried::arrivals()).expect("configured feed");
    carried.load(crate::Stress::Chaos);
    carried.pending_limit = Some(2);
    for _ in 0..3 {
        carried.round(
            &test_cluster().scope(),
            &mut Snapshot::new(),
            now_unix_nanos(),
        );
    }
    assert_eq!(
        std::fs::read_dir(folder(&drop)).expect("the drop").count(),
        2
    );
    assert_eq!(carried.dropped.len(), 2);
    let mut list = Vec::new();
    carried
        .pending_evidence(&mut list)
        .expect("pending manifest");
    let text = String::from_utf8(list).expect("utf8");
    let manifest: toml::Value = toml::from_str(&text).expect("valid TOML");
    let entries = manifest["pending"].as_array().expect("destinations");
    assert_eq!(entries.len(), 2);
    for entry in entries {
        assert_eq!(
            entry["location"].as_str(),
            Some("Sales orders from Party-A")
        );
        assert!(entry.get("bytes").is_none());
    }
}

#[test]
fn real_files_keep_arriving_without_a_monitor_round_and_stop_when_the_worker_joins() {
    let _held = crate::headroom::held();
    let _budget = crate::Headroom::from_free(1.0).make_current();
    let base = scratch("carried-continuous-load");
    let drop = bound(
        Placed::Receive,
        "Sales orders from Party-A",
        "receiver",
        base.to_path_buf(),
    );
    let mut carried =
        Carried::new(std::slice::from_ref(&drop), Carried::arrivals()).expect("configured feed");
    carried.load(crate::Stress::Chaos);
    let traffic = traffic::Traffic::start(carried, &test_cluster().scope(), crate::Stress::Chaos);
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::fs::read_dir(folder(&drop)).expect("the drop").count() <= 16 {
        assert!(
            Instant::now() < deadline,
            "no traffic beyond the initial burst"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let carried = traffic.finish().expect("joined");
    let count = std::fs::read_dir(folder(&drop)).expect("the drop").count();
    assert!((17..=512).contains(&count), "bounded real traffic: {count}");
    assert_eq!(carried.dropped.len(), count);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(
        std::fs::read_dir(folder(&drop)).expect("the drop").count(),
        count
    );
}

#[test]
fn brutal_chaos_and_panic_drop_sixteen_real_documents_per_location_per_round() {
    let base = scratch("carried-load");
    for stress in [
        crate::Stress::Brutal,
        crate::Stress::Chaos,
        crate::Stress::Panic,
    ] {
        let drop = bound(
            Placed::Receive,
            "Sales orders from Party-A",
            "configured-receiver",
            base.join(stress.name()),
        );
        let mut carried = Carried::new(std::slice::from_ref(&drop), Carried::arrivals())
            .expect("configured feed");
        carried.load(stress);
        carried.round(
            &test_cluster().scope(),
            &mut Snapshot::new(),
            now_unix_nanos(),
        );
        let files = std::fs::read_dir(folder(&drop)).expect("the drop");
        assert_eq!(
            files.count(),
            16,
            "actual payload files, not adjusted counters"
        );
    }
}

#[test]
fn a_file_delivered_where_its_route_sends_it_is_fine_and_one_at_another_port_is_done() {
    let base = scratch("carried");
    let cluster = test_cluster();
    let (receiving, sending) = (&cluster.node(0).name, &cluster.node(1).name);
    let drop = bound(
        Placed::Receive,
        "Sales orders from Party-A",
        receiving,
        base.join("in"),
    );
    let erp = bound(
        Placed::Send,
        "Sales orders to ERP",
        sending,
        base.join("erp"),
    );
    let astray = bound(
        Placed::Send,
        "Invoices to Party-A",
        sending,
        base.join("astray"),
    );
    let arrived = Carried::arrivals();
    let bindings = [drop.clone(), erp.clone(), astray.clone()];
    let mut carried = Carried::new(&bindings, Arc::clone(&arrived)).expect("driven");
    let root = cluster.scope();
    let scope = delivery(&root, &drop.placement);
    let location = node::artifact::beneath(
        &format!("{root}/node/{receiving}"),
        node::artifact::ArtifactKind::ReceiveLocation,
        "Sales orders from Party-A",
    );
    assert_eq!(
        scope,
        format!("{location}/delivery"),
        "beneath the Receive Location, by kind and name, on the node it is placed on"
    );
    let mut ported = drop.placement.clone();
    ported.port = Some("Sales orders".to_string());
    assert!(
        delivery(&root, &ported).contains("/ReceivePort/Sales%20orders/ReceiveLocation/"),
        "beneath the Receive Port its design names, as its node publishes it"
    );
    let mut snapshot = Snapshot::new();

    // Dropped, and delivered whole where its route sends it.
    carried.round(&root, &mut snapshot, now_unix_nanos());
    let first = dropped(&drop, 0);
    assert!(carried.verify_delivery().is_err());
    delivered(&first, (&drop, &erp), &arrived);
    carried.settle(&root, Snapshot::new);
    carried.verify_delivery().expect("last arrival judged");
    carried.round(&root, &mut snapshot, now_unix_nanos());
    let fine = verdict(&snapshot, &scope);
    assert_eq!(fine.health, Health::Fine, "{}", fine.evidence);
    assert!(
        fine.evidence
            .contains("1 document(s) delivered whole to Sales orders to ERP"),
        "{}",
        fine.evidence
    );
    assert!(
        !std::fs::exists(folder(&erp).join(&first)).expect("the folder should read"),
        "taken off the Send Port's folder once judged"
    );
    assert!(
        arrived.files.locked().is_empty(),
        "an arrival is let go of once judged"
    );

    // The next, delivered at another Send Port than its route names.
    let second = dropped(&drop, 1);
    delivered(&second, (&drop, &astray), &arrived);
    carried.judge(&root, now_unix_nanos());
    assert!(carried.verify_delivery().is_err());
    carried.round(&root, &mut snapshot, now_unix_nanos());
    let done = verdict(&snapshot, &scope);
    assert_eq!(done.health, Health::Done, "{}", done.evidence);
    assert!(
        done.evidence.contains(&format!(
            "{second} at Invoices to Party-A, routed to Sales orders to ERP"
        )),
        "{}",
        done.evidence
    );
    // The watches stopped before their folders go.
    std::mem::drop(carried);
}

/// A file a Send Port delivers under a name of its own, as one that came in
/// through a listening Receive Location is, is paired with its drop by the
/// stamp its bytes carry, and judged whole where its route sends it.
#[test]
fn a_file_arriving_under_another_name_is_paired_with_its_drop_by_its_stamp() {
    let base = scratch("carried-stamp");
    let cluster = test_cluster();
    let (receiving, sending) = (&cluster.node(0).name, &cluster.node(1).name);
    let drop = bound(
        Placed::Receive,
        "Sales orders from Party-A",
        receiving,
        base.join("in"),
    );
    let erp = bound(
        Placed::Send,
        "Sales orders to ERP",
        sending,
        base.join("erp"),
    );
    let arrived = Carried::arrivals();
    let bindings = [drop.clone(), erp.clone()];
    let mut carried = Carried::new(&bindings, Arc::clone(&arrived)).expect("driven");
    let root = cluster.scope();
    let scope = delivery(&root, &drop.placement);
    let mut snapshot = Snapshot::new();
    carried.round(&root, &mut snapshot, now_unix_nanos());
    let first = dropped(&drop, 0);
    let renamed = "8f3a2c1e-0b7d-4e59-9a61-2d4c8b7e1f00.edi";
    std::fs::copy(folder(&drop).join(&first), folder(&erp).join(renamed)).expect("delivered");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !arrived
        .files
        .locked()
        .keys()
        .any(|(file, _)| file == renamed)
    {
        assert!(Instant::now() < deadline, "{renamed} was never told of");
        std::thread::sleep(Duration::from_millis(5));
    }
    carried.round(&root, &mut snapshot, now_unix_nanos());
    let fine = verdict(&snapshot, &scope);
    assert_eq!(fine.health, Health::Fine, "{}", fine.evidence);
    assert!(
        fine.evidence
            .contains("1 document(s) delivered whole to Sales orders to ERP"),
        "{}",
        fine.evidence
    );
    assert!(
        !std::fs::exists(folder(&erp).join(renamed)).expect("the folder should read"),
        "taken off the Send Port's folder once paired"
    );
    delivered(&first, (&drop, &erp), &arrived);
    carried.judge(&root, now_unix_nanos());
    let problem = carried.verify_delivery().expect_err("late duplicate");
    assert!(
        problem.to_string().contains("Unexpected repeat"),
        "{problem}"
    );
    std::mem::drop(carried);
}

#[test]
fn same_filename_at_two_ports_requires_both_receipts() {
    let base = scratch("carried-fanout");
    let cluster = test_cluster();
    let root = cluster.scope();
    let sending = &cluster.node(1).name;
    let input = bound(
        Placed::Receive,
        "Sales orders from Party-A",
        &cluster.node(0).name,
        base.join("in"),
    );
    let erp = bound(
        Placed::Send,
        "Sales orders to ERP",
        sending,
        base.join("erp"),
    );
    let copy = bound(
        Placed::Send,
        "Invoices to Party-A",
        sending,
        base.join("copy"),
    );
    let arrivals = Carried::arrivals();
    let bindings = [input.clone(), erp.clone(), copy.clone()];
    let mut carried = Carried::new(&bindings, Arc::clone(&arrivals)).expect("driven");
    for index in 0..2 {
        carried.round(&root, &mut Snapshot::new(), now_unix_nanos());
        let name = dropped(&input, index);
        let pending = carried.dropped.values_mut().next().expect("pending order");
        pending.ports.push(copy.placement.name.clone());
        delivered(&name, (&input, &erp), &arrivals);
        if index == 0 {
            carried.judge(&root, now_unix_nanos());
            assert!(carried.verify_delivery().is_err());
        }
        delivered(&name, (&input, &copy), &arrivals);
        carried.settle(&root, Snapshot::new);
        carried
            .verify_delivery()
            .expect("both ports received the order");
    }
    assert_eq!(carried.judged.tally(), (4, 4));
}
