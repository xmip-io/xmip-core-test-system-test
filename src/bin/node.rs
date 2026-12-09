//! One emulated node: a System Process the cluster spawns (ADR-0028 clause 2).
//!
//! ```text
//! node --name <name> --shared <dir> --stress <level> --rounds <n> --snapshot <path>
//!      [--interval-ms <ms>] [--beat-ms <ms>] [--capabilities online+...]
//!      [--role receiving,work-processing] [--nodes <name[=role+role],...>]
//!      [--scenarios <scenario,...>]
//! ```
//!
//! **A node declares its roles** (ADR-0056, amendment 2026-10-01). `--role`
//! says what this node is for — `receiving`, `work-processing`, `sending`,
//! or all three in one process, among the seven roles — in
//! lowercase exactly (`Sending` is no role; the owner's rule of 2026-09-24),
//! and its roles say which stages of the message path it serves; `--nodes`
//! says the same for every node of the cluster, so this one finds the others
//! without asking. Nothing is read out of a name: on 2026-09-19 the rig took
//! a node's stage from its first letter and the owner said *I know, so why do
//! you break it!* A word that is no role is REFUSED with exit code 2 and the
//! words there are (ADR-0055).
//!
//! **It runs the tests that were named** (the owner, 2026-09-19) — its part
//! of the `--scenarios` it is given, every one when none is given. A name
//! that is no scenario is REFUSED with exit code 2 and the scenarios there
//! are; it is never dropped.
//!
//!   - **`RoundTrip`**, for each stage its roles serve, when `--nodes` covers
//!     the whole path: that stage of the message path, handing each pair on
//!     to a node serving the next through the inboxes under
//!     `<shared>/handoff/` (`relay.rs`) — to itself when it serves every
//!     stage, whose Message takes no process hop. A node serving no stage runs no
//!     part of it; the roll runs it whole.
//!   - **`ExclusiveClaim`** and **`DailyBacklog`**, over a directory the whole
//!     cluster shares — `<shared>/exclusive-claim` and
//!     `<shared>/daily-backlog` — so exclusive pickup and backlog draining are
//!     contended by real processes, not threads: the property ADR-0024's
//!     claim exists to prove (`create_new`, `O_EXCL`, across processes).
//!
//! Each round it publishes its own snapshot, under
//! `xmip:///<cluster>/node/<name>/...`, atomically to `<path>`; the cluster
//! merges every node's file and adds the rollup the surface owes (ADR-0027
//! decision 8).
//!
//! **It beats** (the owner, 2026-09-26; `heartbeat.rs`). First, within
//! milliseconds of its start — before it audits, declares or loads a test —
//! and then every `--beat-ms` while it works, a tenth of a second unless
//! given, it writes a beat to `<path>` with the extension `beat`: when, and
//! how many rounds it has finished. The cluster tells a node that is alive
//! and busy with a long round from one that hangs by those beats alone.
//!
//! It exits after `<n>` rounds — `0` means until stopped — or as soon as
//! `<shared>/stop` appears, checked between rounds. Another node deleting or
//! claiming what this one was about to take is a lost race and a normal
//! outcome; nothing here treats it as an error. The stress level sets the
//! injected fault rates (none at `calm`), and the interval is the pause
//! between rounds, a quarter of a second unless given. The Node capability
//! `online` gates what is outside the cluster only: a node declaring none
//! takes handoffs like any other.
//!
//! **It hears itself** (ADR-0065, amendment 2026-09-29; `eventing.rs`): two
//! Parties subscribe in its own hub, it raises an Event for each stage whose
//! standing changed, and publishes what its hub holds with its snapshot.
//!
//! **It routes by its Subscriptions** (ADR-0013, amendment 2026-09-30;
//! `subscribing.rs`): a node whose roles serve process binds the System Tests'
//! `RoundTrip` Application as a real node binds one, routes what its process
//! stage hands on through its Subscriptions, and publishes them with its
//! snapshot. It keeps no operate listener, so no operator acts on it: an
//! act is asked at a node's door and reaches its node through Xmip Storage
//! (ADR-0014, amendment 2026-11-13).
//!
//! Each round it publishes what it declared at `<node>/capability`, its roles
//! and its Node capabilities, so a surface reads them from the snapshot
//! rather than from its name.
//!
//! **It audits** (ADR-0062): `start` with its scope, roles, stress and
//! scenarios, `stop` when its rounds are done or it was told to stop, a
//! refused argument as the failure to `start`, a failed publish as a
//! failure, and every panic as `unhandled` — into `XMIP_AUDIT_DIRECTORY`,
//! else the operating system's log (`process_audit.rs`).
//!
//! Its command line is read by the library's `node_arguments.rs`.

#![expect(
    clippy::print_stderr,
    reason = "a refused node says why where a person who started it by hand reads it"
)]

use std::process::ExitCode;
use std::sync::Arc;

use observe::Snapshot;
use observe::publication::write_atomic;
use xaudit::program_audit::ProgramAudit;
use xmip_core_test_system_test::eventing::Eventing;
use xmip_core_test_system_test::node_arguments::{Arguments, USAGE, parse};
use xmip_core_test_system_test::roster::Roster;
use xmip_core_test_system_test::scenario::{DAILY_BACKLOG, EXCLUSIVE_CLAIM, ROUND_TRIP, drives};
use xmip_core_test_system_test::subscribing::Subscribing;
use xmip_core_test_system_test::{
    DailyBacklog, Error, ExclusiveClaim, Heartbeat, Relay, cluster_name, cluster_root, node_toml,
};
use xmip_core_test_system_test::{image, process_audit};

/// What the node can do, recorded each round: the capability it declared,
/// its roles and its Node capabilities, `online` among them where it may
/// assume the internet (ADR-0056, amendment 2026-11-24).
fn record_capability(snapshot: &mut Snapshot, node: &str, arguments: &Arguments) {
    snapshot.record_health(record(
        observe::capability::scope(node),
        arguments.capability.evidence(),
    ));
}

/// A node is of the cluster that spawned it, which says so; it never invents
/// one (ADR-0052). Refused, in words and audited, where none is named.
fn refused_without_cluster(audit: &ProgramAudit) -> Option<ExitCode> {
    if cluster_name().is_some() {
        return None;
    }
    let problem = "REFUSED: a node is of a cluster, and none is named; the cluster \
                   that spawns it sets XMIP_SYSTEM_TEST_CLUSTER.";
    process_audit::fail(audit, "start", format_args!("node: {problem}"));
    eprintln!("{problem}");
    Some(ExitCode::from(2))
}

fn main() -> ExitCode {
    // The command line is read before anything else, so the first beat is
    // the first thing a node does: alive within milliseconds of its start,
    // and alive while a round runs. The cluster judges a hang by missed
    // beats, never by a slow round (the owner, 2026-09-26).
    let parsed = parse(std::env::args().skip(1));
    let heart = parsed
        .as_ref()
        .ok()
        .map(|arguments| Heartbeat::start(&arguments.snapshot, arguments.beat));

    // The name is the image's own — xmip-system-test-<cluster>-node-<node>
    // where a cluster named it — so the declaration, the audit and the
    // process list agree (ADR-0053, amendment 2026-09-20).
    let called = image::this_process("xmip-system-test-node");
    let audit = process_audit::program(&called);
    audit.watch_panics();

    let arguments = match parsed {
        Ok(arguments) => arguments,
        Err(problem) => {
            process_audit::fail(&audit, "start", format_args!("node: {problem}"));
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };

    if let Some(refused) = refused_without_cluster(&audit) {
        return refused;
    }
    let node = format!("{}/node/{}", cluster_root(), arguments.name);
    // Every record from here, the panic hook's too, carries the location this
    // node declares, so a reader knows whose it is (ADR-0062, amendment
    // 2026-09-29).
    audit.locate(&node);

    // What this process says of itself while it runs (ADR-0053), and what it
    // was started with, so Get-XmipTestNode reads the declaration and never
    // parses this command line again.
    let _declared = declaration(called, &node, &arguments)
        .and_then(|declaration| process_audit::declared(&declaration))
        .inspect_err(|error| {
            let problem = format!("node {}: could not declare itself: {error}", arguments.name);
            process_audit::fail(&audit, "declare", &problem);
        })
        .ok();
    say_started(&audit, &node, &arguments);

    let shared = &arguments.shared;
    let chosen = &arguments.scenarios;
    // This node's own `--role` is the last word on itself; the roster says
    // what the others declared, so it knows who can take the next stage.
    let roster = arguments
        .roster
        .clone()
        .declared(&arguments.name, arguments.capability.clone());
    let subscribing = subscribing(&arguments, &roster, &node, &audit);
    let mut relays = relays(&arguments, &roster, &node, subscribing.as_ref());
    let mut exclusive_claim = drives(chosen, EXCLUSIVE_CLAIM).then(|| {
        let scope = format!("{node}/{EXCLUSIVE_CLAIM}");
        ExclusiveClaim::shared(scope, shared.join(EXCLUSIVE_CLAIM)).at(arguments.stress)
    });
    let mut daily_backlog = drives(chosen, DAILY_BACKLOG).then(|| {
        DailyBacklog::shared(
            format!("{node}/{DAILY_BACKLOG}"),
            shared.join(DAILY_BACKLOG),
        )
    });
    let stop = shared.join("stop");
    let mut eventing = Eventing::start(&node, &arguments.capability, &audit);

    let mut round = 0;
    while arguments.rounds == 0 || round < arguments.rounds {
        // A stop file that cannot be looked for is no stop: the cluster's
        // own wait ends the node then.
        if std::fs::exists(&stop).unwrap_or(false) {
            break;
        }
        round += 1;

        let mut snapshot = Snapshot::new();
        for relay in &mut relays {
            let ticked = relay.tick();
            snapshot.merge(&ticked);
        }
        if let Some(exclusive_claim) = exclusive_claim.as_mut() {
            snapshot.merge(&exclusive_claim.tick());
        }
        if let Some(daily_backlog) = daily_backlog.as_mut() {
            snapshot.merge(&daily_backlog.tick());
        }
        record_capability(&mut snapshot, &node, &arguments);
        eventing.round(&mut snapshot);
        if let Some(subscribing) = &subscribing {
            subscribing.round(&mut snapshot);
        }

        let hops = relays
            .iter()
            .flat_map(|relay| relay.hops().links().cloned())
            .collect();
        // A snapshot that cannot be written is audited like a file that
        // cannot: the last good file stays either way.
        let published = node_toml(&node, &snapshot, hops)
            .and_then(|text| write_atomic(&arguments.snapshot, &text).map_err(Error::of));
        if let Err(error) = published {
            let problem = format!(
                "node {}: could not publish to {}: {error}",
                arguments.name,
                arguments.snapshot.display()
            );
            process_audit::fail(&audit, "publish", &problem);
        }
        if let Some(heart) = heart.as_ref() {
            heart.round();
        }

        if !arguments.interval.is_zero() && (arguments.rounds == 0 || round < arguments.rounds) {
            std::thread::sleep(arguments.interval);
        }
    }

    stop_all(&audit, &arguments.name, relays, heart);
    process_audit::stop(&audit, &[("node", &node), ("rounds", &round.to_string())]);
    ExitCode::SUCCESS
}

/// Each relay's readers stopped and waited for, as the drop of one did
/// until the operation redo (2026-12-09), and the heart last; a panic in
/// either is audited as a failure.
fn stop_all(audit: &ProgramAudit, name: &str, relays: Vec<Relay>, heart: Option<Heartbeat>) {
    for relay in relays {
        if let Err(error) = relay.stop() {
            process_audit::fail(audit, "receive", format_args!("node {name}: {error}"));
        }
    }
    if let Some(Err(error)) = heart.map(Heartbeat::stop) {
        process_audit::fail(audit, "beat", format_args!("node {name}: {error}"));
    }
}

/// The node's declaration: its name, its scope and its purpose, and the
/// flags it runs by, each under the key a reader of the declaration takes it
/// by (ADR-0053), and in words which node of which cluster it is (amendment
/// 2026-12-06).
fn declaration(
    called: String,
    node: &str,
    arguments: &Arguments,
) -> Result<::node::Declaration, Error> {
    let interval = arguments.interval.as_millis().to_string();
    let cluster = cluster_name().unwrap_or_default();
    let described = ::node::executable::SYSTEM_TEST_NODE.instance(&arguments.name, Some(&cluster));
    let said = [
        (::node::declaration::DESCRIPTION, described.description),
        ("node", arguments.name.clone()),
        ("shared", arguments.shared.display().to_string()),
        ("stress", arguments.stress.name().to_string()),
        ("rounds", arguments.rounds.to_string()),
        ("snapshot", arguments.snapshot.display().to_string()),
        ("interval_ms", interval),
        ("role", arguments.capability.words()),
        ("capabilities", arguments.capability.declared().join("+")),
    ];

    let declaration =
        ::node::Declaration::new(called, node, ::node::Purpose::Test).map_err(Error::told)?;
    said.into_iter()
        .try_fold(declaration, |declaration, (key, value)| {
            declaration.with(key, value)
        })
        .map_err(Error::told)
}

/// The node's `start` record: its scope and everything it was told.
fn say_started(audit: &ProgramAudit, node: &str, arguments: &Arguments) {
    process_audit::start(
        audit,
        &[
            ("node", node),
            ("role", &arguments.capability.words()),
            ("capabilities", &arguments.capability.named()),
            ("stress", arguments.stress.name()),
            ("scenarios", &arguments.scenarios.join(",")),
            ("rounds", &arguments.rounds.to_string()),
            ("shared", &arguments.shared.display().to_string()),
            ("snapshot", &arguments.snapshot.display().to_string()),
        ],
    );
}

/// The node's Subscriptions, when its roles serve process and `RoundTrip` was
/// chosen: its `RoundTrip` Application bound and read as a real node reads its
/// configuration. One that will not start is audited, and the node runs on
/// without it.
fn subscribing(
    arguments: &Arguments,
    roster: &Roster,
    node: &str,
    audit: &ProgramAudit,
) -> Option<Arc<Subscribing>> {
    let processes = arguments.capability.can(::node::Stage::Process);
    if !drives(&arguments.scenarios, ROUND_TRIP) || !processes || roster.refusal().is_some() {
        return None;
    }
    Subscribing::start(node, &arguments.name, roster, &arguments.shared, audit)
        .map(Arc::new)
        .inspect_err(|problem| process_audit::fail(audit, "subscribe", problem))
        .ok()
}

/// One relay per stage this node's roles serve, when `RoundTrip` was
/// chosen, each knowing from `roster` who can take the next stage.
fn relays(
    arguments: &Arguments,
    roster: &Roster,
    node: &str,
    subscribing: Option<&Arc<Subscribing>>,
) -> Vec<Relay> {
    if !drives(&arguments.scenarios, ROUND_TRIP) {
        return Vec::new();
    }
    let shared = &arguments.shared;
    let work = shared.join("work").join(&arguments.name);
    arguments
        .capability
        .stages()
        .into_iter()
        .filter_map(|stage| {
            Relay::new(
                &arguments.name,
                node.to_string(),
                stage,
                roster,
                shared,
                &work,
            )
            .map(|relay| relay.at(arguments.stress).subscribing(subscribing.cloned()))
        })
        .collect()
}

/// One health record of the node's own, always fine: what it declared, its
/// roles and its Node capabilities. The cluster's board reads both per node
/// (ADR-0045, ADR-0056), and the topology takes a node's stages from the
/// capability record rather than from its name.
fn record(scope: String, evidence: String) -> observe::HealthRecord {
    observe::HealthRecord {
        scope,
        health: observe::Health::Fine,
        severity: 0,
        evidence,
        observed_unix_nanos: observe::now_unix_nanos(),
    }
}
