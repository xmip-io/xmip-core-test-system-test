//! The cluster process a roll spawns: started, watched, read and stopped.
//!
//! 2026-09-19, the owner: *even clusters have to be spawned as processes
//! during tests.* The roll is the test — it chooses the scenarios, sets the
//! stress, judges and draws the board — the cluster is a System Process the
//! roll starts (ADR-0053), and the nodes are System Processes the cluster
//! starts. Each declares itself, so `Get-XmipProcess` shows the tree.
//!
//! What the roll knows of its cluster it reads from the file the cluster
//! publishes, which is the same bridge a cluster reads its nodes over
//! (ADR-0027 decision 8): a node answers for itself, and whoever asks
//! assembles the view. The roll merges that file into the snapshot it
//! publishes, so `<Cluster>-snapshot.xmip` keeps its path and its shape.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use observe::topology::draw::system_process;
use observe::{Health, HealthRecord, Snapshot, now_unix_nanos};

use super::Orders;
use crate::handoff::Hop;
use crate::report::node_from_toml;

/// How long a tick waits for the cluster to publish something new before it
/// goes on with what it has.
const GRACE: Duration = Duration::from_secs(2);
/// How long `stop` waits for the cluster to leave on its own. Longer than the
/// cluster's own wait for its nodes, because it stops them before it goes.
const STOP_WAIT: Duration = Duration::from_secs(10);

/// One cluster process, as the roll that spawned it holds it.
#[derive(Debug)]
pub struct Spawned {
    child: Option<Child>,
    exit: Option<std::process::ExitStatus>,
    /// The directory the cluster shares with its nodes; `stop` in it is how
    /// the whole tree is asked to leave.
    shared: PathBuf,
    /// The file the cluster publishes its own snapshot to.
    path: PathBuf,
    text: String,
    published: Snapshot,
    hops: Vec<Hop>,
}

impl Spawned {
    /// Start one cluster process called `cluster` over `shared`, publishing to
    /// `path`, spawning the nodes `orders` names.
    ///
    /// The cluster's scope root is `xmip:///<cluster>`, which it reads from
    /// `XMIP_SYSTEM_TEST_CLUSTER` as its nodes do, so it is set on the child
    /// here and inherited all the way down.
    ///
    /// # Errors
    ///
    /// When the process cannot be started.
    pub fn start(
        binary: &Path,
        cluster: &str,
        orders: &Orders,
        shared: &Path,
        path: &Path,
    ) -> io::Result<Self> {
        std::fs::create_dir_all(shared)?;
        // The image says which cluster this is: xmip-system-test-<cluster>-cluster
        // rather than one more xmip-system-test-cluster row (ADR-0053,
        // amendment 2026-09-20).
        let image = crate::image::of(binary, (cluster, "cluster"))?;
        let mut command = Command::new(image);
        command
            .env("XMIP_SYSTEM_TEST_CLUSTER", cluster)
            .args(["--name", cluster, "--stress", orders.stress.name()])
            // Each node with what it was declared with, never its name alone.
            .args(["--nodes", &orders.roster.text()])
            // The cluster rolls until the roll stops it; its nodes run its
            // rounds, which is what `orders` carries.
            .args(["--rounds", "0"]);
        // And each node's Node capabilities beside its roles (ADR-0056,
        // amendment 2026-11-24).
        let declared = orders.roster.capabilities_text();
        if !declared.is_empty() {
            command.args(["--capabilities", &declared]);
        }
        if !orders.scenarios.is_empty() {
            command.args(["--scenarios", &orders.scenarios.join(",")]);
        }
        let child = command
            .arg("--shared")
            .arg(shared)
            .arg("--snapshot")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()?;
        Ok(Self {
            child: Some(child),
            exit: None,
            shared: shared.to_path_buf(),
            path: path.to_path_buf(),
            text: String::new(),
            published: Snapshot::new(),
            hops: Vec::new(),
        })
    }

    /// One round of the roll's half: wait, within a grace period, for the
    /// cluster to publish anew, and answer with what it last published.
    pub fn tick(&mut self) -> &Snapshot {
        let started = Instant::now();
        loop {
            self.reap();
            if !self.alive() || self.read() || started.elapsed() > GRACE {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        &self.published
    }

    /// The handoffs the cluster's nodes delivered, per link — what the
    /// topology draws between them.
    #[must_use]
    pub fn hops(&self) -> &[Hop] {
        &self.hops
    }

    /// The status of a cluster that left before the roll asked it to.
    pub(crate) fn unexpected_exit(&mut self) -> Option<std::process::ExitStatus> {
        self.reap();
        self.exit
    }

    /// Whether the cluster process is still running.
    #[must_use]
    pub const fn alive(&self) -> bool {
        self.child.is_some()
    }

    /// Ask the cluster to leave — the stop file the whole tree watches — wait
    /// for it to stop its own nodes and go, and end it if it stays.
    pub fn stop(&mut self) {
        if !self.alive() {
            return;
        }
        self.ask_to_leave();
        let started = Instant::now();
        while self.alive() && started.elapsed() < STOP_WAIT {
            self.reap();
            std::thread::sleep(Duration::from_millis(25));
        }
        if let Some(mut child) = self.child.take() {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "a cluster that cannot be killed has ended already, and one ended \
                          is all the roll waits for; the wait reaps it either way"
            )]
            {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    /// The stop file the whole tree watches, written: the signal alone,
    /// never waited on.
    fn ask_to_leave(&self) {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "a stop file not written is a wait the kill after it ends"
        )]
        let _ = std::fs::write(self.shared.join("stop"), b"stop");
    }

    /// Read the cluster's file; a changed one is parsed. True when this read
    /// brought something new.
    fn read(&mut self) -> bool {
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return false;
        };
        if text == self.text {
            return false;
        }
        let Ok((snapshot, hops)) = node_from_toml(&text) else {
            return false;
        };
        self.published = snapshot;
        self.hops = hops;
        self.text = text;
        true
    }

    fn reap(&mut self) {
        if let Some(child) = self.child.as_mut()
            && let Ok(Some(status)) = child.try_wait()
        {
            self.child = None;
            self.exit = Some(status);
            self.hops.clear();
            self.text.clear();
            self.published = Snapshot::new();
            self.published.record_health(HealthRecord {
                scope: system_process(&crate::support::cluster_root()),
                health: Health::Done,
                severity: 90,
                evidence: format!("cluster process exited with {status}"),
                observed_unix_nanos: now_unix_nanos(),
            });
            self.ask_to_leave();
        }
    }
}

impl Drop for Spawned {
    /// A roll that ends any other way leaves no cluster behind, and no nodes
    /// under it: the cluster is asked to leave, so it stops its own, and is
    /// never waited for here ([`Spawned::stop`] waits).
    fn drop(&mut self) {
        if self.alive() {
            self.ask_to_leave();
        }
    }
}
