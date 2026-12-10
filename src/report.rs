//! Writing a snapshot and its history where a monitoring surface can read them.
//!
//! The System Tests and the readers (the GUI, the CLI) are separate processes;
//! the bridge between them is a file. It is written **atomically** — a temp file
//! flushed to the device and renamed over the target, by
//! `observe::publication::write_atomic`, the one writer every publisher
//! uses — so a reader never catches a half-written file, or an empty one,
//! even after a week of ticks.
//!
//! **The snapshot's shape is not this file's.** It is `observe::Publication`'s,
//! which writes it and reads it, and which a surface reads through the
//! runtime's library (open problem 25): this file names the publisher, adds
//! the handoffs a node's own file carries for the cluster. The history and
//! the activity are `observe::Curve`'s and `observe::Recent`'s the same way.
//!
//! **TOML, not JSON.** On disk the estate is TOML — the owner's rule, the same
//! reason `architecture.json` was deleted for `architecture.toml`; JSON is
//! reserved for what lives in memory or on the wire.

use observe::{Activity, Curve, History, Publication, Recent, Run, Snapshot, Topology};
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::handoff::Hop;

/// The handoffs a node delivered, per link, beside its publication in its
/// own file; a roll writes none — it draws them as the topology's links.
#[derive(Default, Serialize, Deserialize)]
struct Handoffs {
    #[serde(default)]
    hops: Vec<Hop>,
}

/// What the System Tests call themselves as the publisher at `node`.
fn source(node: &str) -> String {
    format!("System Tests — {node}")
}

/// A roll's snapshot: the records beneath `node`, every count at the scope
/// it was recorded at — a stage of a node, a scenario — and, when the roll
/// has them, the communication topology under `[topology]` and what the run
/// was started with under `[run]`; and how its cluster is named, under
/// `[cluster]`, the Reference Environment's short name and file. A reader
/// sums what is beneath any scope it is asked about. Until 2026-09-26 a roll
/// summed every kind at `node` and wrote only the sums, so every surface
/// showed a dash for every figure of every node and stage while the
/// cluster's own file held them.
///
/// # Errors
///
/// Where the snapshot cannot be written as TOML, in the writer's words:
/// nothing is written then, and the last good file stays.
pub fn roll_toml(
    node: &str,
    snapshot: &Snapshot,
    topology: Option<Topology>,
    run: Option<Run>,
) -> Result<String, Error> {
    Publication::whole(&source(node), node, snapshot)
        .with_naming(Some(crate::reference_environment::naming()))
        .with_topology(topology)
        .with_run(run)
        .to_toml()
        .map_err(Error::told)
}

/// A node's own file: its records, every count at the scope it was recorded
/// at — two tests on one node count the same kinds, and the cluster must
/// tell them apart — and the handoffs it delivered, per link.
///
/// # Errors
///
/// Where the publication or the handoffs cannot be written as TOML, in the
/// writer's words.
pub fn node_toml(node: &str, snapshot: &Snapshot, hops: Vec<Hop>) -> Result<String, Error> {
    let mut text = Publication::whole(&source(node), node, snapshot)
        .to_toml()
        .map_err(Error::told)?;
    if !hops.is_empty() {
        text.push('\n');
        text.push_str(&toml::to_string(&Handoffs { hops }).map_err(Error::of)?);
    }
    Ok(text)
}

/// The snapshot a node published and the handoffs it delivered, read back
/// from the file [`node_toml`] wrote — the other half of the bridge, for a
/// cluster assembling itself from the files its nodes wrote (ADR-0027
/// decision 8).
///
/// # Errors
///
/// When the text is not a publication, in the reader's words.
pub fn node_from_toml(text: &str) -> Result<(Snapshot, Vec<Hop>), Error> {
    let publication = Publication::read(text).map_err(Error::told)?;
    let handoffs: Handoffs = toml::from_str(text).map_err(Error::of)?;
    Ok((publication.into_snapshot(), handoffs.hops))
}

/// The node's throughput over time as the file `Get-XmipHistory` reads:
/// `observe::Curve`, its own series at its exact scope, oldest first.
/// ADR-0029.
///
/// # Errors
///
/// Where the curve cannot be written as TOML, in the writer's words.
pub fn history_toml(node: &str, history: &History) -> Result<String, Error> {
    Curve::of(node, history).to_toml().map_err(Error::told)
}

/// The recent individual items beneath `node`, newest first, as
/// `observe::Recent` writes them. ADR-0032.
///
/// # Errors
///
/// Where the items cannot be written as TOML, in the writer's words.
pub fn activity_toml(node: &str, activity: &Activity) -> Result<String, Error> {
    Recent::of(node, activity).to_toml().map_err(Error::told)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Schedule;
    use crate::support::{cluster_root, path, test_cluster};
    use observe::Counted;
    use std::assert_matches;

    #[test]
    fn a_ticked_schedule_serializes_to_toml_with_records_and_counts() {
        let dir = crate::support::scratch("report");
        let root = cluster_root();
        let mut schedule = Schedule::new(root.as_str(), &*dir).over(crate::support::three(&dir));
        let snapshot = schedule.tick();

        let text = roll_toml(&root, &snapshot, None, None).expect("the snapshot should be written");
        let parsed: toml::Table = text.parse().expect("the snapshot should be TOML");

        assert_eq!(parsed["node"].as_str(), Some(root.as_str()));
        assert_ne!(
            parsed["records"]
                .as_array()
                .expect("records should be written")
                .as_slice(),
            [] as [toml::Value; 0]
        );
        assert_ne!(
            parsed["counts"]
                .as_array()
                .expect("counts should be written")
                .as_slice(),
            [] as [toml::Value; 0]
        );
    }

    #[test]
    fn a_written_snapshot_reads_back_whole() {
        let dir = crate::support::scratch("report-readback");
        let root = cluster_root();
        let receive = format!("{root}/ReceiveLocation");
        let mut schedule = Schedule::new(root.as_str(), &*dir).over(crate::support::three(&dir));
        let written = schedule.tick();

        let text = roll_toml(&root, &written, None, None).expect("the snapshot should be written");
        let (read, hops) = node_from_toml(&text).expect("the snapshot should read back");
        assert!(hops.is_empty(), "a roll writes no handoffs");

        let before: Vec<_> = written.health(&root);
        let after: Vec<_> = read.health(&root);
        assert_eq!(before, after, "every record survives the round trip");
        assert_eq!(
            read.measure(&root, Counted::Bytes).map(|count| count.value),
            written
                .measure(&root, Counted::Bytes)
                .map(|count| count.value),
            "the node's counts survive at the node's scope"
        );
        assert_eq!(
            read.measure(&receive, Counted::Streams)
                .map(|count| count.value),
            written
                .measure(&receive, Counted::Streams)
                .map(|count| count.value),
            "a count stays at the kind it was taken at, so a stage has figures"
        );
        assert_matches!(
            read.measure(&receive, Counted::Streams)
                .map(|count| count.value),
            Some(_)
        );
        // A snapshot is no `Debug`: what failed is told by the error alone.
        assert_matches!(node_from_toml("not = [toml").map(drop), Err(_));
    }

    #[test]
    fn a_nodes_file_carries_its_handoffs_beside_its_publication() {
        let cluster = test_cluster();
        let [receiving, processing, _] = path(&cluster);
        let node = format!("{}/node/{receiving}", cluster.scope());
        let hop = Hop {
            from: receiving.to_string(),
            from_stage: "receive".to_string(),
            to: processing.to_string(),
            to_stage: "process".to_string(),
            count: 3,
            last_unix_nanos: 7,
        };
        let mut snapshot = Snapshot::new();
        snapshot.record_health(observe::HealthRecord {
            scope: format!("{node}/ReceiveLocation/tcp"),
            health: observe::Health::Fine,
            severity: 0,
            evidence: "3/3".to_string(),
            observed_unix_nanos: 7,
        });

        let text = node_toml(&node, &snapshot, vec![hop.clone()])
            .expect("the node's file should be written");
        let (read, hops) = node_from_toml(&text).expect("the node's file should read back");

        assert_eq!(hops, [hop]);
        assert_eq!(read.health(&node), snapshot.health(&node));
    }

    #[test]
    fn history_serializes_to_toml_points() {
        let dir = crate::support::scratch("report-history");
        let root = cluster_root();
        let mut schedule = Schedule::new(root.as_str(), &*dir).over(crate::support::three(&dir));
        let mut history = History::default();
        // As a roll records a round: the node's rollup beside every scope's own
        // series, since a count sits at the stage that took it (curve.rs).
        crate::record_round(&mut history, &root, &schedule.tick());
        crate::record_round(&mut history, &root, &schedule.tick());

        let text = history_toml(&root, &history).expect("the history should be written");
        let parsed: toml::Table = text.parse().expect("the history should be TOML");

        let points = parsed["points"]
            .as_array()
            .expect("points should be written");
        assert_ne!(points.as_slice(), [] as [toml::Value; 0]);
        assert!(
            points
                .iter()
                .any(|p| p["counted"].as_str() == Some("bytes"))
        );
    }
}
