//! A cluster's nodes made idle by hand, and what a pass over them then
//! costs: what the idle-pass test (`tests/spawned`) and the crate's timing
//! program (`tests/measured`) both read. Behind `test-support`: a test's,
//! never a roll's.

use std::path::Path;
use std::time::{Duration, Instant};

use observe::{Health, HealthRecord, Snapshot};

use super::Cluster;
use crate::heartbeat::{self, Beat};

/// What one idle pass over a cluster's nodes showed.
#[derive(Clone, Debug)]
pub struct IdlePass {
    /// What each pass cost a node, in the order the passes ran: what the
    /// timing program holds, the fastest of five (`xcore::latency`).
    pub per_node: Vec<Duration>,
    /// Whether each node's publication was parsed once, and never again.
    pub parsed_once: bool,
}

impl Cluster {
    /// Each node's publication written in `dir` as the size a brutal node
    /// writes, under `idle`'s scope, and a beat beside it saying its first
    /// round is done, each only the caller writes; read once, and then
    /// `passes` times more.
    ///
    /// # Panics
    ///
    /// Where a publication or a beat cannot be written.
    #[expect(
        clippy::expect_used,
        reason = "a test's helper: the test's own folder takes what it writes, and a test \
                  that cannot write there fails here, saying which"
    )]
    pub fn idle_pass(&mut self, dir: &Path, idle: &str, passes: u32) -> IdlePass {
        let mut published = Snapshot::new();
        for leaf in 0..2_000 {
            published.record_health(HealthRecord {
                scope: format!("{idle}/exclusive-claim/file/{leaf}"),
                health: Health::Fine,
                severity: 0,
                evidence: "one holder at a time".to_string(),
                observed_unix_nanos: 7,
            });
        }
        let text = crate::report::node_toml(idle, &published, Vec::new())
            .expect("the idle publication should be written");
        let beat = toml::to_string(&Beat {
            unix_nanos: 7,
            rounds: 1,
        })
        .expect("a beat should serialize");
        for (index, node) in self.nodes.iter_mut().enumerate() {
            node.path = dir.join(format!("idle-{index}.xmip"));
            std::fs::write(&node.path, &text).expect("a publication should be written");
            std::fs::write(heartbeat::beside(&node.path), &beat).expect("a beat should be written");
        }
        self.read_all();
        let first = self.nodes.iter().all(|node| node.parses == 1);
        let nodes = u32::try_from(self.nodes.len()).expect("a test's nodes should be few");
        let per_node = (0..passes)
            .map(|_| {
                let started = Instant::now();
                self.read_all();
                started.elapsed() / nodes
            })
            .collect();
        IdlePass {
            per_node,
            parsed_once: first && self.nodes.iter().all(|node| node.parses == 1),
        }
    }
}
