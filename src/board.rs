//! The board a roll draws: every leaf of the snapshot, as a person reads it.
//!
//! Two views of the same round, chosen by where standard output goes. A live
//! terminal is cleared and reprinted in place, so the board stands still and
//! the numbers move. A redirected one — `Start-XmipTest` redirects the roll's
//! output to `roll-<start time>.log` — is appended to, one line per round,
//! because a screen-clearing escape in a log file is noise a reader has to
//! step over.
//!
//! A node's leaves are left out of both while the node is fine: a brutal roll
//! is twenty node processes and seven tests, and the rollup row is what an
//! operator watches. A node that is not fine appears in full, which is the
//! moment its leaves are worth the room.

use std::io::{self, Write};
use std::path::Path;

use observe::{Health, HealthRecord, Snapshot};

use crate::real::RealNode;
use crate::run::found;

/// The full board, cleared and reprinted in place — a live terminal view.
fn redraw(node: &str, round: u64, snapshot: &Snapshot) {
    #[expect(
        clippy::let_underscore_must_use,
        reason = "a board no terminal takes is lost with the terminal; the roll's work does not \
                  change for it"
    )]
    let _ = drawn(&mut io::stdout().lock(), node, round, snapshot);
}

/// The full board on `out`.
fn drawn(out: &mut impl Write, node: &str, round: u64, snapshot: &Snapshot) -> io::Result<()> {
    write!(out, "\x1b[2J\x1b[H")?;
    writeln!(
        out,
        "Xmip System Tests — rolling every scenario   (round {round})"
    )?;
    writeln!(out, "{:-<86}", "")?;

    let prefix = format!("{node}/");
    for record in pairs(node, snapshot) {
        let leaf = record.scope.trim_prefix(prefix.as_str());
        writeln!(
            out,
            "  {:<44} {:<7} sev {:>3}   {}",
            leaf,
            word(record.health),
            record.severity,
            record.evidence
        )?;
    }

    writeln!(out, "{:-<86}", "")?;
    writeln!(
        out,
        "  rollup at {node}: {}",
        word(snapshot.worst(node).unwrap_or(Health::Fine))
    )?;
    writeln!(out, "\n  ctrl-c to stop")?;
    out.flush()
}

/// The leaves that are Done a round names, each on its line.
const NAMED: usize = 10;

/// One line per round, for a piped run: the rollup, and the first leaf that
/// is not fine. What is Done has a line of its own beneath, for a failed
/// delivery stays until someone acts on it, and a leaf that only holds must
/// not hide it (open problem 716).
fn summarize(node: &str, round: u64, snapshot: &Snapshot) {
    #[expect(
        clippy::let_underscore_must_use,
        reason = "a line no log takes is lost with the log; the roll's work does not change for it"
    )]
    let _ = summarized(&mut io::stdout().lock(), node, round, snapshot);
}

/// The round's line on `out`.
fn summarized(out: &mut impl Write, node: &str, round: u64, snapshot: &Snapshot) -> io::Result<()> {
    let worst = snapshot.worst(node).map_or("NONE", word);
    let shown = pairs(node, snapshot);
    let count = shown.len();

    write!(out, "round {round:>4}: {worst}  ({count} leaves)")?;
    if let Some(record) = shown.iter().find(|record| record.health != Health::Fine) {
        write!(out, "  — worst {}: {}", record.scope, record.evidence)?;
    }
    writeln!(out)?;
    let mut done = shown.iter().filter(|one| one.health == Health::Done);
    for record in done.by_ref().take(NAMED) {
        writeln!(out, "  DONE {}: {}", record.scope, record.evidence)?;
    }
    let more = done.count();
    if more > 0 {
        writeln!(out, "  DONE and {more} more")?;
    }
    out.flush()
}

/// The rows the board shows: every leaf, except that a node's leaves appear
/// only when not fine — the nodes' rollup row always does, and an operator
/// drills into a node from there.
#[must_use]
pub fn pairs(node: &str, snapshot: &Snapshot) -> Vec<HealthRecord> {
    let nodes = format!("{node}/node/");
    let mut records = snapshot.health(node);
    records.retain(|record| !record.scope.starts_with(&nodes) || record.health != Health::Fine);
    records.sort_by(|left, right| left.scope.cmp(&right.scope));
    records
}

/// The word a health carries on the board. The estate says its outcomes in
/// words and never in color alone.
#[must_use]
pub const fn word(health: Health) -> &'static str {
    match health {
        Health::Fine => "FINE",
        Health::Paused => "PAUSED",
        Health::Working => "WORKING",
        Health::Stressed => "STRESSED",
        Health::Exhausted => "EXHAUSTED",
        Health::Holding => "HOLDING",
        Health::Done => "DONE",
    }
}

/// What a round says on the console: drawn whole where a person watches it
/// live — the board, which real nodes answered and where it publishes — and
/// summed in a line otherwise.
pub fn said(
    (live, round): (bool, u64),
    (root, snapshot): (&str, &Snapshot),
    real: &[RealNode],
    published: &Path,
) {
    if live {
        redraw(root, round, snapshot);
        if let Some(line) = found(real) {
            println!("{line}");
        }
        println!("  publishing to {}", published.display());
    } else {
        summarize(root, round, snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::test_cluster;

    fn recorded(scope: &str, health: Health) -> HealthRecord {
        HealthRecord {
            scope: scope.to_string(),
            health,
            severity: 0,
            evidence: "recorded".to_string(),
            observed_unix_nanos: 1,
        }
    }

    #[test]
    fn a_healthy_node_keeps_its_leaves_off_the_board() {
        let cluster = test_cluster();
        let mut snapshot = Snapshot::new();
        let leaf = format!("{}/round-trip/tcp/json", cluster.scope());
        let node_leaf = format!("{}/leaf", cluster.node_scope(1));
        snapshot.record_health(recorded(&leaf, Health::Fine));
        snapshot.record_health(recorded(&node_leaf, Health::Fine));

        let shown = pairs(&cluster.scope(), &snapshot);
        let scopes: Vec<&str> = shown.iter().map(|record| record.scope.as_str()).collect();

        assert!(scopes.contains(&leaf.as_str()));
        assert!(
            !scopes.contains(&node_leaf.as_str()),
            "a fine node's leaves stay off the board: {scopes:?}"
        );
    }

    /// Problem 716: eight failed deliveries stood behind a chaos leaf that
    /// only held.
    #[test]
    fn a_round_names_every_leaf_that_is_done_whatever_stands_before_it() {
        let cluster = test_cluster();
        let mut snapshot = Snapshot::new();
        let chaos = format!("{}/chaos", cluster.scope());
        snapshot.record_health(recorded(&chaos, Health::Holding));
        for at in 0..=NAMED {
            let delivery = format!("{}/{at:02}/delivery", cluster.node_scope(0));
            snapshot.record_health(recorded(&delivery, Health::Done));
        }

        let mut said = Vec::new();
        summarized(&mut said, &cluster.scope(), 1, &snapshot).expect("written");
        let said = String::from_utf8(said).expect("text");

        let first = format!("  DONE {}/00/delivery: recorded", cluster.node_scope(0));
        assert!(said.lines().any(|line| line == first), "{said}");
        assert_eq!(said.matches("/delivery: recorded").count(), NAMED);
        assert!(said.ends_with("  DONE and 1 more\n"), "{said}");
    }

    #[test]
    fn a_node_that_is_not_fine_appears_in_full() {
        let cluster = test_cluster();
        let mut snapshot = Snapshot::new();
        let node_leaf = format!("{}/leaf", cluster.node_scope(1));
        snapshot.record_health(recorded(&node_leaf, Health::Stressed));

        let shown = pairs(&cluster.scope(), &snapshot);

        assert_eq!(shown.len(), 1, "the leaf that is not fine is shown");
        assert_eq!(word(Health::Stressed), "STRESSED");
        assert_eq!(word(Health::Fine), "FINE");
    }

    /// A piped run's round is one line: the rollup, the count, and the
    /// worst leaf where one is not fine.
    #[test]
    fn a_round_is_one_line_naming_a_leaf_that_is_not_fine() {
        let cluster = test_cluster();
        let mut snapshot = Snapshot::new();
        let leaf = format!("{}/round-trip/tcp/json", cluster.scope());
        snapshot.record_health(recorded(&leaf, Health::Stressed));
        let worst = snapshot.worst(&cluster.scope()).map_or("NONE", word);

        let mut out = Vec::new();
        summarized(&mut out, &cluster.scope(), 7, &snapshot).expect("written");

        assert_eq!(
            String::from_utf8(out).expect("text"),
            format!("round    7: {worst}  (1 leaves)  — worst {leaf}: recorded\n")
        );
    }
}
