//! Every node of a run that is neither real nor simulated: started by the
//! run as `xmip-service`, a process of the assembled service, from an image
//! named for the node, `xmip-system-test-<cluster>-node-<name>` (ADR-0053
//! clause 4), on this
//! computer — test level 1 with nodes the same code runs as on machines of
//! their own (ADR-0028, amendment 2026-10-22). The run is their environment
//! and gives each what an environment gives a machine's node: its slice of
//! the Reference Environment under the run's cluster name, its
//! certificate from the System Tests' authority, kept across runs
//! (`environment::authority`, `provision::node`), each of
//! its planes an address on loopback where a machine's has its own, the
//! name of each Storage node resolved to the address it serves on, and the
//! bindings that place the file's Applications on the run's nodes — each
//! Receive Location a drop folder of the run's, each Send Port a folder the
//! run reads (`bindings`). Every node that does not keep Xmip Storage
//! reaches the Storage nodes over Xmip's mutual TLS, as on machines of
//! their own.
//!
//! The rig follows what each publishes over its local endpoint, as it
//! follows a real node's (`real::gathered`), and drives them through their Receive
//! Locations (`carried`), through the far ends outside the cluster
//! (`external`). It stops them by ending their input, the stop a
//! node a test started takes, and waits for each to drain.

mod chaos;
mod given;
mod reason;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use node::{Capability, NodeRole};

use crate::Error;
use crate::audited::Stopped;
pub use crate::carried::Binding;
use crate::real::RealNode;
use crate::roster::Roster;

pub use given::endpoint;
use given::{cluster_text, configured, placed};

/// How long a node may take to say it accepts work: a bound on the test,
/// never on Xmip.
pub(crate) const STARTING: Duration = Duration::from_mins(1);

/// How long a node may take to drain once its input ends.
pub(crate) const STOPPING: Duration = Duration::from_secs(30);

/// The nodes the run started, and where their Applications are bound.
pub struct Served {
    started: Vec<Started>,
    pub bindings: Vec<Binding>,
}

impl std::fmt::Debug for Served {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Served")
            .field("started", &self.started.len())
            .field("bindings", &self.bindings.len())
            .finish()
    }
}

/// One node the run started: whether it keeps Xmip Storage, and its
/// process.
struct Started {
    stores: bool,
    capability: Capability,
    child: Child,
    name: String,
    scope: String,
    image: PathBuf,
    configuration: PathBuf,
    area: PathBuf,
    accepting: Option<Receiver<String>>,
}

/// What each node of the run declares, from the run's cluster file: its
/// roles and its Node capabilities (`configure::cluster::capabilities`),
/// which the run writes as it was given them or as the System Tests' own
/// file declares them (`Write-XmipTestCluster`; ADR-0056, amendment
/// 2026-11-24).
fn roles() -> Result<Vec<(String, Capability)>, Error> {
    let (_, text) = crate::environment::cluster_file()?;
    configure::cluster::capabilities(&text).map_err(Error::told)
}

/// Whether any of `names` declares the Storage role: only then can the
/// nodes the run starts reach Xmip Storage, and only then does it start
/// them, every node simulated where none does.
///
/// # Errors
///
/// Where the run's cluster file cannot be read.
pub fn stores(names: &[&str]) -> Result<bool, Error> {
    Ok(roles()?
        .iter()
        .any(|node| names.contains(&node.0.as_str()) && keeps_storage(node)))
}

impl Served {
    /// Start every node of `names`, a run of `cluster` whose roster is
    /// `roster`, as the `xmip-service` at `service`, beneath `base`: the
    /// nodes keeping Xmip Storage first, the rest once those accept work.
    /// The real nodes the rig reads them as, each at its local endpoint.
    ///
    /// # Errors
    ///
    /// REFUSED, in words naming the node, where its configuration cannot be
    /// written, its certificate issued, or it does not start.
    pub fn start(
        (cluster, roster): (&str, &Roster),
        names: &[&str],
        (base, service): (&Path, &Path),
    ) -> Result<(Self, Vec<RealNode>), Error> {
        let area = base.join("served");
        let declared: Vec<(String, Capability)> = roles()?
            .into_iter()
            .filter(|(name, _)| names.contains(&name.as_str()))
            .collect();
        let placed = placed(&declared, &area)?;
        let text = cluster_text(cluster, &declared, &placed)?;
        let mut started = Vec::new();
        let stores: Vec<&(String, Capability)> =
            declared.iter().filter(|node| keeps_storage(node)).collect();
        let rest: Vec<&(String, Capability)> = declared
            .iter()
            .filter(|node| !keeps_storage(node))
            .collect();
        for group in [stores, rest] {
            let mut waiting = Vec::new();
            for node in group {
                let (name, stores) = (&node.0, keeps_storage(node));
                let spawning =
                    configured(&text, (cluster, name), &area).and_then(|configuration| {
                        let image = imaged(service, (cluster, name))?;
                        let (child, said) = spawned(&image, &configuration, &area)?;
                        Ok((
                            Started {
                                stores,
                                capability: node.1.clone(),
                                child,
                                name: name.clone(),
                                scope: format!("xmip:///{cluster}/node/{name}"),
                                image,
                                configuration,
                                area: area.clone(),
                                accepting: None,
                            },
                            said,
                        ))
                    });
                match spawning {
                    Ok((process, said)) => {
                        waiting.push((name, said, process.configuration.clone()));
                        started.push(process);
                    }
                    Err(problem) => {
                        started.iter_mut().for_each(Started::ended);
                        return Err(Error::failed(
                            format!("REFUSED: {name}, as xmip-service"),
                            problem,
                        ));
                    }
                }
            }
            for (name, said, configuration) in waiting {
                let scope = format!("xmip:///{cluster}/node/{name}");
                if let Err(problem) = accepting(&said, &scope) {
                    started.iter_mut().for_each(Started::ended);
                    let why = reason::of(&configuration);
                    return Err(Error::refused(format!(
                        "REFUSED: {name}, started as xmip-service, {problem}: {why}"
                    )));
                }
            }
        }
        let real = declared
            .iter()
            .map(|(name, _)| {
                RealNode::local(
                    (cluster, name),
                    &endpoint(cluster, name),
                    roster.capability(name),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok((
            Self {
                started,
                bindings: placed,
            },
            real,
        ))
    }

    /// Stop every node it started: the nodes that keep no Storage first,
    /// each by the end of its input, then the Storage nodes, each waited
    /// for to drain, and one that does not killed. What they left to be
    /// read: each Storage node's databases and where each Location was.
    #[must_use]
    pub fn stop(self) -> Stopped {
        let left = Stopped {
            stores: self
                .started
                .iter()
                .filter(|one| one.stores)
                .map(|one| (one.name.clone(), one.configuration.clone()))
                .collect(),
            bindings: self.bindings,
        };
        let (stores, rest): (Vec<Started>, Vec<Started>) =
            self.started.into_iter().partition(|one| one.stores);
        for mut group in [rest, stores] {
            for one in &mut group {
                drop(one.child.stdin.take());
            }
            for mut one in group {
                if !exited(&mut one.child, STOPPING) {
                    one.ended();
                }
            }
        }
        left
    }
}

impl Started {
    /// Killed, where it did not drain.
    #[expect(
        clippy::let_underscore_must_use,
        reason = "a node that would not drain is killed at best: one that has exited \
                  since cannot be, and the run goes on either way"
    )]
    fn ended(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Whether `child` exited within `within`: asked each tenth of a second, a
/// stop's drain being what it waits out. A node's, and a far end's
/// (`crate::external`).
pub(crate) fn exited(child: &mut Child, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => return false,
        }
    }
}

/// The image the node `name` of `cluster` runs `service` as:
/// `xmip-system-test-<cluster>-node-<name>`, the name ADR-0053 clause 4 gives
/// every System Tests node, linked to `service`, so it says what
/// `xmip-service` says; that a test started it, which node it is and of
/// which cluster, it declares. From 2026-10-22, when the run first started
/// nodes of the assembled service (ADR-0028, amendment 2026-10-22), until
/// 2026-12-06 they ran as `xmip-service` itself, eleven rows of one name
/// (ADR-0053, amendment 2026-12-06).
///
/// # Errors
///
/// The image could not be laid down, in words.
fn imaged(service: &Path, (cluster, name): (&str, &str)) -> Result<PathBuf, Error> {
    crate::image::of_node(service, (cluster, name))
        .map_err(|error| Error::failed("its image", error))
}

/// `service` started over `configuration` in a console of its own, its
/// input held open until the run ends it, what it says written to
/// `console.log` beside its configuration and handed on. A log that cannot
/// be made or written costs the log alone; once the run no longer listens,
/// what the node says still goes to the log, and its output is still read
/// to its end.
#[expect(
    clippy::let_underscore_must_use,
    reason = "the log is kept at best, and the run stops listening once the node accepts work"
)]
fn spawned(
    service: &Path,
    configuration: &Path,
    area: &Path,
) -> Result<(Child, Receiver<String>), Error> {
    let folder = configuration.parent().unwrap_or(area);
    let errors = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(reason::LOG))
        .map_err(Error::of)?;
    let mut command = Command::new(service);
    command
        .arg("--configuration")
        .arg(configuration)
        .args(["--console", "--purpose", "test"])
        .env("XMIP_INSTALLATION_MODE", "Test")
        .env(runtime::declared::DIRECTORY_VARIABLE, area.join("process"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(errors));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|error| Error::failed(format!("{} did not start", service.display()), error))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::refused("its output"))?;
    let log = folder.join("console.log");
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let mut kept = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .ok();
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(kept) = kept.as_mut() {
                let _ = writeln!(kept, "{line}");
            }
            let _ = tell.send(line);
        }
    });
    Ok((child, told))
}

/// Whether the node said, within the bound, that `scope` accepts work.
///
/// # Errors
///
/// What it said instead, where it never did.
fn accepting(said: &Receiver<String>, scope: &str) -> Result<(), Error> {
    let deadline = Instant::now() + STARTING;
    let accepts = format!("{scope} accepts work");
    let mut last = None;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match said.recv_timeout(left) {
            Ok(line) if line.contains(&accepts) => return Ok(()),
            Ok(line) => last = Some(line),
            // Timed out, or the node's output ended: either way it never
            // said so.
            Err(_) => {
                return Err(Error::refused(format!(
                    "never said it accepts work: {}",
                    last.as_deref().unwrap_or("it said nothing")
                )));
            }
        }
    }
}

/// Whether `node` declares the Storage role, and so keeps Xmip Storage.
fn keeps_storage((_, declares): &(String, Capability)) -> bool {
    declares
        .roles()
        .iter()
        .any(|role| matches!(role, NodeRole::Storage | NodeRole::Witness))
}
