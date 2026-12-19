//! One cluster: a System Process a roll spawns, which spawns and supervises
//! its own nodes (the owner, 2026-09-19: *even clusters have to be spawned as
//! processes during tests*).
//!
//! ```text
//! cluster --name <cluster> --shared <dir> --nodes <a[=role+role],b,...>
//!         --stress <level> --rounds <n> --snapshot <path>
//!         [--capabilities <a=online+...,b=...>] [--scenarios <a,b>]
//!         [--interval-ms <ms>]
//! ```
//!
//! `--nodes` carries what each node is **declared** with — `<node>=receiving`,
//! `<node>=work-processing+sending`, or a bare name for a node that declares no
//! role — and the cluster passes each node's own to it as `--role`
//! (ADR-0056, amendment 2026-10-01). A role word is lowercase exactly, and
//! any other word is REFUSED (`node::NodeRole::declared`). `--capabilities`
//! carries each node's Node capabilities, `<node>=online+erp-direct`, passed
//! on as its own `--capabilities` (amendment 2026-11-24). It infers
//! nothing: a name is not a role.
//!
//! The tree the owner asked for is three deep. `xmip-system-test-roll` is the
//! test: it chooses the scenarios, sets the stress, judges and draws the
//! board. `xmip-system-test-cluster` is this — the cluster itself, which owns
//! the store its nodes share, starts one `xmip-system-test-node` per name,
//! watches each, restarts one that hangs, merges what each published, adds the
//! rollup at `xmip:///<cluster>/node` that no node can say about itself
//! (ADR-0027 decision 8), and publishes all of it to `--snapshot` atomically
//! each round. The roll merges that one file into the snapshot the prompt, the
//! CLI and the GUI read.
//!
//! Each of the three declares itself where it starts (ADR-0053): this one as
//! `xmip-system-test-cluster` at `xmip:///<cluster>`, purpose Test.
//!
//! **Bad input is refused at the door** (ADR-0055). Every argument is checked
//! before a node is spawned: an unknown or malformed value is REFUSED with
//! exit code 2, naming what was wrong and what would be right. The scope root
//! is `XMIP_SYSTEM_TEST_CLUSTER`, as it is for a roll and for a node, so
//! `--name` must be that same word — records that hang under another cluster
//! would be found out only on a board.
//!
//! It rolls until `--rounds` are done — `0` means until stopped — or as soon
//! as `<shared>/stop` appears, checked between rounds. However it ends, it
//! stops its own nodes before it goes: nothing is orphaned.
//!
//! **It audits** (ADR-0062): `start` with its name, nodes, stress and
//! snapshot once its orders are checked, `stop` when it has stopped its
//! nodes, every refusal as the failure to `start`, a failed spawn or publish
//! as a failure, and every panic as `unhandled` — into
//! `XMIP_AUDIT_DIRECTORY`, else the operating system's log
//! (`process_audit.rs`).

use std::fmt;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use observe::publication::write_atomic;
use xaudit::program_audit::ProgramAudit;
use xmip_core_test_system_test::cluster::{Cluster, Orders, node_binary};
use xmip_core_test_system_test::roster::Roster;
use xmip_core_test_system_test::scenario;
use xmip_core_test_system_test::stress::Stress;
use xmip_core_test_system_test::{Error, cluster_name, cluster_root, node_toml};
use xmip_core_test_system_test::{image, process_audit};

/// What the command line said.
struct Arguments {
    /// The cluster's name: the last segment of its scope root.
    name: String,
    /// The directory the cluster and its nodes share — handoffs, the
    /// contended tests' stores, the nodes' own snapshots, and `stop`.
    shared: PathBuf,
    /// Every node to spawn, one process each, with the roles each is
    /// declared with and the Node capabilities `--capabilities` gives it,
    /// `online` among them where it may assume the internet (ADR-0056,
    /// amendment 2026-11-24); the cluster passes them on and infers nothing.
    nodes: Roster,
    stress: Stress,
    /// The scenarios every node is told to run; empty means every one.
    scenarios: Vec<String>,
    /// Rounds the cluster publishes before it stops; `0` runs until stopped.
    rounds: u64,
    /// Where the cluster publishes its own snapshot.
    snapshot: PathBuf,
    interval: Duration,
}

const USAGE: &str = "usage: cluster --name <cluster> --shared <dir> \
     --nodes <a[=role+role],b,...> --stress <level> --rounds <n> \
     --snapshot <path> [--capabilities <a=online+...,b=...>] [--scenarios <a,b>] \
     [--interval-ms <ms>]\n\
     example: cluster --name CL1 --shared shared \
     --nodes RX1=receiving,WP1=work-processing,TX1=sending \
     --stress calm --rounds 0 --snapshot CL1-snapshot.xmip\n\
     The names are the tester's and mean nothing to Xmip; each node's roles are \
     what follows its =.";

fn main() -> ExitCode {
    // The name is the image's own, so the declaration and the audit say what
    // Get-Process says (ADR-0053, amendment 2026-09-20).
    let called = image::this_process("xmip-system-test-cluster");
    let audit = process_audit::program(&called);
    audit.watch_panics();

    let arguments = match parse(std::env::args().skip(1)) {
        Ok(arguments) => arguments,
        Err(problem) => return refuse(&audit, problem),
    };
    let root = cluster_root();
    let named = cluster_name();
    if named.as_deref() != Some(arguments.name.as_str()) {
        return refuse(
            &audit,
            format_args!(
                "REFUSED: the scope root is XMIP_SYSTEM_TEST_CLUSTER and it says {}, not {}; \
                 a cluster is started by a roll, which sets it.",
                named.as_deref().unwrap_or("nothing"),
                arguments.name
            ),
        );
    }

    // What this process says of itself while it runs (ADR-0053): the cluster
    // is the scope it is, and everything the System Tests run is test. Every
    // record from here carries it (ADR-0062, amendment 2026-09-29). It says
    // in words which cluster it is (amendment 2026-12-06).
    audit.locate(&root);
    let said = ::node::executable::SYSTEM_TEST_CLUSTER.instance(&arguments.name, None);
    let declaration = ::node::Declaration::new(called, &root, ::node::Purpose::Test)
        .map_err(Error::told)
        .map(|declaration| declaration.described(said.description));
    let _declared =
        process_audit::declared_or_failed(&audit, format_args!("cluster {root}"), declaration);

    let orders = Orders::of(arguments.stress, arguments.nodes, 0)
        .driving(&arguments.scenarios)
        .in_cluster(&arguments.name);
    if let Some(refusal) = orders.refusal() {
        return refuse(&audit, refusal);
    }

    let binary = match node_binary() {
        Ok(binary) => binary,
        Err(error) => return refuse(&audit, format_args!("REFUSED: {error}")),
    };
    process_audit::start(
        &audit,
        &[
            ("cluster", &root),
            ("nodes", &orders.roster.text()),
            ("stress", arguments.stress.name()),
            ("scenarios", &arguments.scenarios.join(",")),
            ("rounds", &arguments.rounds.to_string()),
            ("shared", &arguments.shared.display().to_string()),
            ("snapshot", &arguments.snapshot.display().to_string()),
        ],
    );
    let snapshots = arguments.shared.join("snapshots");
    let spawning = Cluster::spawn(&binary, &orders, &arguments.shared, &snapshots);
    let mut cluster = match spawning {
        Ok(cluster) => cluster,
        Err(error) => {
            let problem = format!("cluster {root}: no nodes: {error}");
            process_audit::fail(&audit, "spawn-nodes", &problem);
            return ExitCode::FAILURE;
        }
    };

    let stop = arguments.shared.join("stop");
    let mut chaos = xmip_core_test_system_test::chaos::Chaos::new(arguments.stress);
    let mut round = 0;
    while arguments.rounds == 0 || round < arguments.rounds {
        // A stop file that cannot be looked for is no stop: the roll's own
        // wait ends the cluster then.
        if std::fs::exists(&stop).unwrap_or(false) {
            break;
        }
        round += 1;
        if let Some(chaos) = chaos.as_mut() {
            chaos.tick(&mut cluster, &audit);
        }

        // Published only when the view changed: an unchanged one is neither
        // written here nor read again by the roll (the owner, 2026-09-26).
        cluster.tick();
        if !cluster.changed() {
            if !arguments.interval.is_zero() {
                std::thread::sleep(arguments.interval);
            }
            continue;
        }
        // A view that cannot be written is audited like a file that cannot:
        // the last good file stays either way.
        let published = node_toml(&root, cluster.view(), cluster.hops())
            .and_then(|text| write_atomic(&arguments.snapshot, &text).map_err(Error::of));
        if let Err(error) = published {
            let problem = format!(
                "cluster {root}: could not publish to {}: {error}",
                arguments.snapshot.display()
            );
            process_audit::fail(&audit, "publish", &problem);
        }

        if !arguments.interval.is_zero() && (arguments.rounds == 0 || round < arguments.rounds) {
            std::thread::sleep(arguments.interval);
        }
    }

    // However this ends, its nodes end with it: no orphans.
    let restored = chaos
        .as_mut()
        .map(|chaos| chaos.restore(&mut cluster, &audit));
    cluster.stop();
    process_audit::stop(
        &audit,
        &[("cluster", &root), ("rounds", &round.to_string())],
    );
    if let Some(Err(problem)) = restored {
        process_audit::fail(&audit, "chaos-recovery", problem);
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Say what was wrong and what would be right, audit it as the failure to
/// `start`, and start nothing (ADR-0055).
#[expect(
    clippy::print_stderr,
    reason = "the usage goes where a person who started the cluster by hand reads it"
)]
fn refuse(audit: &ProgramAudit, problem: impl fmt::Display) -> ExitCode {
    process_audit::fail(audit, "start", format_args!("cluster: {problem}"));
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

/// `--flag value` pairs, every required one present and well-formed.
fn parse(args: impl Iterator<Item = String>) -> Result<Arguments, Error> {
    let mut name = None;
    let mut shared = None;
    let mut nodes = None;
    let mut declared = None;
    let mut stress = None;
    let mut scenarios = Vec::new();
    let mut rounds = None;
    let mut snapshot = None;
    let mut interval = Duration::from_millis(250);

    let mut args = args.peekable();
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| Error::refused(format!("{flag} needs a value")))?;
        match flag.as_str() {
            "--name" => name = Some(cluster_named(&value)?),
            "--shared" => shared = Some(PathBuf::from(value)),
            "--nodes" => nodes = Some(Roster::parse(&value)?),
            "--capabilities" => declared = Some(value),
            "--stress" => stress = Some(level(&value)?),
            "--scenarios" => scenarios = scenario::chosen(Some(&value))?,
            "--rounds" => rounds = Some(number(&flag, &value)?),
            "--snapshot" => snapshot = Some(PathBuf::from(value)),
            "--interval-ms" => interval = Duration::from_millis(number(&flag, &value)?),
            other => {
                return Err(Error::refused(format!(
                    "REFUSED: no flag is called {other}; the flags are --name, --shared, \
                     --nodes, --capabilities, --stress, --scenarios, --rounds, --snapshot and \
                     --interval-ms"
                )));
            }
        }
    }

    let nodes: Roster = nodes.ok_or_else(|| {
        Error::refused(
            "REFUSED: --nodes is required; --nodes <node>=receiving,<node>=work-processing,\
             <node>=sending names them and what each declares",
        )
    })?;
    Ok(Arguments {
        name: name.ok_or_else(|| {
            Error::refused("REFUSED: --name is required; a cluster is named, never invented")
        })?,
        shared: shared.ok_or_else(|| {
            Error::refused("REFUSED: --shared is required; it is the store the nodes share")
        })?,
        nodes: nodes.declaring(declared.as_deref().unwrap_or_default())?,
        stress: stress.ok_or_else(|| {
            Error::refused(format!(
                "REFUSED: --stress is required; it is one of {}",
                Stress::NAMES.join(", ")
            ))
        })?,
        scenarios,
        rounds: rounds.ok_or_else(|| {
            Error::refused("REFUSED: --rounds is required; 0 rolls until stopped")
        })?,
        snapshot: snapshot.ok_or_else(|| {
            Error::refused("REFUSED: --snapshot is required; it is where the cluster publishes")
        })?,
        interval,
    })
}

/// A cluster's name: letters, digits and hyphens, starting with a letter —
/// the same shape a node's name takes, `Start-XmipTest -Nodes`
/// ([`image::shaped`]).
fn cluster_named(value: &str) -> Result<String, Error> {
    let named = value.trim();
    if image::shaped(named) {
        Ok(named.to_string())
    } else {
        Err(Error::refused(format!(
            "REFUSED: a cluster's name is letters, digits and hyphens starting with a \
             letter: not {named}"
        )))
    }
}

/// A stress level by name, or a refusal naming the four there are.
fn level(value: &str) -> Result<Stress, Error> {
    Stress::parse(value).ok_or_else(|| {
        Error::refused(format!(
            "REFUSED: no stress level is called {value}; the levels are {}",
            Stress::NAMES.join(", ")
        ))
    })
}

#[expect(
    clippy::map_err_ignore,
    reason = "the flag and the value are the words the person reads; the parser's own \
              would change what the refusal says"
)]
fn number(flag: &str, value: &str) -> Result<u64, Error> {
    value
        .parse()
        .map_err(|_| Error::refused(format!("REFUSED: {flag} wants a whole number, not {value}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use configure::fixture::test_cluster;

    /// The test cluster's name, and its receiving, work processing and
    /// sending node.
    fn named() -> (String, [String; 3]) {
        let cluster = test_cluster();
        let path = ["receiving", "work-processing", "sending"]
            .map(|role| cluster.with_role(role).name.clone());
        (cluster.name, path)
    }

    fn arguments(extra: &[&str]) -> Result<Arguments, Error> {
        let (cluster, [receiving, processing, sending]) = named();
        let nodes = format!("{receiving}=receiving,{processing}=work-processing,{sending}=sending");
        let snapshot = format!("{cluster}-cluster.xmip");
        let required = [
            "--name",
            &cluster,
            "--shared",
            "s",
            "--nodes",
            &nodes,
            "--stress",
            "calm",
            "--rounds",
            "0",
            "--snapshot",
            &snapshot,
        ];
        parse(required.iter().chain(extra).map(ToString::to_string))
    }

    #[test]
    fn the_required_flags_are_read_and_the_optional_ones_have_the_nodes_defaults() {
        let (cluster, [receiving, processing, sending]) = named();
        let bare = arguments(&[]).expect("the required flags suffice");
        assert_eq!(bare.name, cluster);
        assert_eq!(
            bare.nodes.names(),
            [receiving.as_str(), processing.as_str(), sending.as_str()]
        );
        assert_eq!(
            bare.nodes.capability(&processing).words(),
            "work-processing"
        );
        assert_eq!(bare.stress, Stress::Calm);
        assert_eq!(bare.interval, Duration::from_millis(250));
        assert!(bare.nodes.capabilities_text().is_empty() && bare.scenarios.is_empty());

        let declared = format!("{receiving}=online, {sending}=online+erp-direct");
        let told = arguments(&[
            "--capabilities",
            &declared,
            "--scenarios",
            "Round-Trip",
            "--interval-ms",
            "500",
        ])
        .expect("all three are well formed");
        assert_eq!(told.nodes.capability(&receiving).declared(), ["online"]);
        assert_eq!(
            told.nodes.capability(&sending).declared(),
            ["online", "erp-direct"]
        );
        assert_eq!(
            told.nodes.capability(&processing).declared(),
            [] as [String; 0]
        );
        assert!(arguments(&["--capabilities", "nobody=online"]).is_err());
        assert_eq!(told.scenarios, ["round-trip"]);
        assert_eq!(told.interval, Duration::from_millis(500));
    }

    /// ADR-0055: a refusal says it refused, what was wrong and what would be
    /// right — and nothing is spawned, because parsing comes first.
    #[test]
    fn every_malformed_argument_is_refused_with_what_would_be_right() {
        let (cluster, [receiving, ..]) = named();
        let relaying = format!("{receiving}=relay");
        for (extra, wrong, right) in [
            (["--stress", "gentle"], "gentle", "brutal"),
            (["--name", "9lives"], "9lives", "starting with a letter"),
            (["--rounds", "many"], "many", "whole number"),
            (["--scenarios", "pingpong"], "pingpong", "exclusive-claim"),
            (
                ["--nodes", relaying.as_str()],
                "relay",
                "receiving, work-processing, sending",
            ),
            (["--wobble", "yes"], "--wobble", "the flags are"),
        ] {
            let refusal = arguments(&extra)
                .err()
                .unwrap_or_else(|| panic!("{extra:?}"))
                .to_string();
            assert!(refusal.starts_with("REFUSED"), "{refusal}");
            assert!(refusal.contains(wrong), "{refusal}");
            assert!(refusal.contains(right), "{refusal}");
        }

        for missing in [
            "--name",
            "--shared",
            "--nodes",
            "--stress",
            "--rounds",
            "--snapshot",
        ] {
            let receives = format!("{receiving}=receiving");
            let given: Vec<String> = [
                "--name",
                cluster.as_str(),
                "--shared",
                "s",
                "--nodes",
                receives.as_str(),
            ]
            .into_iter()
            .chain(["--stress", "calm", "--rounds", "0", "--snapshot", "z.xmip"])
            .map(ToString::to_string)
            .collect();
            let without = given
                .chunks(2)
                .filter(|pair| pair[0] != missing)
                .flatten()
                .cloned();
            let refusal = parse(without).err().expect(missing).to_string();
            assert!(refusal.contains(missing), "{refusal}");
        }
    }
}
