//! Carried: the rig is the Parties and the company's ERP, trading real
//! documents through the cluster's configured flows (the owner, 2026-11-10:
//! *Do your [System Tests] test, promotion thing*; ADR-0028, amendments
//! 2026-10-22 and 2026-11-11). Each round it drops into each Receive
//! Location placed (`configure::placed`) the next of that Location's own
//! documents (`documents.rs`), named `<document>-<n>.edi`. The node routes it
//! by what the document says — its message type and recipient, promoted by
//! the cluster's Subscriptions — to a Send Port another node sends, and the
//! file arrives where that Send Port is placed. The receiving node writes it
//! to the Ledger on a Storage node, the sending node takes its Message from
//! there: neither keeps Xmip Storage itself.
//!
//! Where it drops and reads is a [`Spot`]: a folder of the run's for the
//! nodes it starts on this computer (`served`), and on the Parties' far
//! end for the nodes on machines of their own, each Location a user's
//! directory there (`far_end`) — the same placement either way. On this
//! computer the far ends outside the cluster carry the files, each a
//! process of its own (`crate::external`; ADR-0028, amendment 2026-11-22):
//! each round the sender whose turn it is drops each Location's document,
//! and the receiver a Send Port delivers to takes what arrives and tells
//! of it, into a folder of its own where it is judged.
//!
//! **The judge** (`judged.rs`): a file must arrive whole, its bytes the
//! ones dropped, where the Send Port its route names is placed; one at
//! another Send Port, or with other bytes, is Done. Each Receive Location's
//! verdict is published beneath it on the node it is placed on,
//! `<node>/ReceivePort/<Port>/ReceiveLocation/<Location>/delivery`, by kind
//! and name as its node publishes it: Fine while every
//! file arrived or is younger than [`GRACE`], Stressed while one is older
//! and not yet [`LOST`], Done naming it once one is, with the fastest and
//! the median time from drop to arrival and the Send Ports it was routed
//! to. The rig publishes no counts: the figures are the nodes'.
//!
//! **The fault every fifty seconds** (`rotation::struck`): where the run
//! strikes, the struck Location's Party also sends, once in its turn, a
//! real document no Subscription takes. The node keeps it in its Dead
//! Message Queue, where Replay acts on it, and the Location's verdict is
//! Stressed for the strike, saying why. As local processes the turn also
//! makes one placed Send Port's folder unwritable for its ten seconds
//! (`struck.rs`): the node's sends to it are refused and tried again after
//! their backoff, and a file held so is delivered once the strike ends.
//!
//! Arrivals are told — by the file system for a folder, by the far end as a
//! client closes what it wrote — never looked for on a timer. Each drop and
//! each arrival is a recent item with where it came from and went to
//! (ADR-0032), the activity a run of served nodes publishes.

mod dropping;
mod judged;
mod judging;
pub(crate) mod spot;
mod stamp;
mod struck;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use configure::placed::{Placed, Placement};
use observe::{Activity, Snapshot};
use runtime::directory_watch::DirectoryWatch;

use crate::Error;
use crate::documents::{Document, Documents};
use crate::external::Externals;
use spot::seen;
pub use spot::{Arrived, Binding, Spot, delivery};

/// How long a file may take before it is overdue: a bound on the test,
/// never on Xmip.
pub const GRACE: Duration = Duration::from_secs(5);

/// How long an overdue file may take before it is lost.
pub const LOST: Duration = Duration::from_secs(60);

/// One file dropped: what it was called, into which Location, when, its
/// bytes, stamped, and the Send Port its route names — none for a document
/// no Subscription takes.
struct Dropped {
    name: String,
    location: usize,
    at: Instant,
    port: Option<String>,
    bytes: Vec<u8>,
}

/// One file arrived, by its stamp: the Send Port whose spot it reached,
/// when, and its bytes, taken off that spot.
struct Came {
    port: String,
    seen: Instant,
    bytes: Vec<u8>,
}

/// One Receive Location placed, its spot, its own documents and the next.
struct Location {
    binding: Binding,
    documents: Vec<Document>,
    next: usize,
}

/// The drops, the files dropped into them, and what arrived.
pub struct Carried {
    drops: Vec<Location>,
    ports: BTreeMap<String, Binding>,
    unrouted: Vec<Document>,
    documents: Documents,
    /// Each file dropped and not yet judged, by its stamp.
    dropped: BTreeMap<String, Dropped>,
    /// What the spots told of, by file name, as they told it.
    arrived: Arrived,
    /// What arrived, by the stamp its bytes carry, not yet judged.
    came: BTreeMap<String, Came>,
    /// The run's tag, the head of every stamp it drops.
    run: String,
    judged: judged::Judged,
    activity: Activity,
    striking: bool,
    struck_turn: Option<u64>,
    /// The placed Send Ports' folders the fault strikes, as local processes.
    send_strike: struck::SendStrike,
    /// The Send Port the last strike held, and until when.
    held: Option<struck::Held>,
    _watching: Vec<DirectoryWatch>,
    next: u64,
    /// The rounds dropped so far: whose turn each sender's is.
    rounds: u64,
    /// The far ends carrying the files, where the run started them.
    far: Option<Externals>,
}

impl std::fmt::Debug for Carried {
    /// The run's tag, its counts and its far ends: the watches and the
    /// activity behind it are other owners' and say nothing of themselves.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Carried")
            .field("run", &self.run)
            .field("drops", &self.drops.len())
            .field("ports", &self.ports.len())
            .field("dropped", &self.dropped.len())
            .field("rounds", &self.rounds)
            .field("far", &self.far)
            .finish_non_exhaustive()
    }
}

impl Carried {
    /// Drive `bindings` itself: each folder made and each Send Port's
    /// watched; a far end's Send Port directories tell `arrived`, which they
    /// were made with ([`told`]). Each Receive Location takes its own
    /// documents.
    ///
    /// # Errors
    ///
    /// A folder that cannot be made or watched, the documents that do not
    /// read, or a Receive Location with none, in words.
    pub fn new(bindings: &[Binding], arrived: Arrived) -> Result<Self, Error> {
        Self::built(bindings, arrived, None)
    }

    /// Drive `bindings` through the far ends `far` started over them
    /// (`Externals::start`): each document dropped by the sender its
    /// Location's opening names, and each Send Port judged where its
    /// receiver takes what it delivers, `judged`, told of by that receiver
    /// in `arrived`.
    ///
    /// # Errors
    ///
    /// As [`Carried::new`].
    pub fn through(
        bindings: &[Binding],
        arrived: Arrived,
        far: (Externals, Vec<Binding>),
    ) -> Result<Self, Error> {
        Self::built(bindings, arrived, Some(far))
    }

    fn built(
        bindings: &[Binding],
        arrived: Arrived,
        far: Option<(Externals, Vec<Binding>)>,
    ) -> Result<Self, Error> {
        let (far, judged) = far.map_or((None, Vec::new()), |(far, judged)| (Some(far), judged));
        let documents = Documents::shipped()?;
        let mut watching = Vec::new();
        let mut ports = BTreeMap::new();
        let mut drops = Vec::new();
        let mut folders: Vec<(String, PathBuf)> = Vec::new();
        for binding in bindings {
            // A Work Process runs on its nodes; the rig drops into and reads
            // nothing of it.
            if binding.placement.placed == Placed::Process {
                continue;
            }
            if let Spot::Folder(folder) = &binding.spot {
                std::fs::create_dir_all(folder)
                    .map_err(|error| Error::failed(folder.display().to_string(), error))?;
                if binding.placement.placed == Placed::Send {
                    folders.push((binding.placement.name.clone(), folder.clone()));
                }
            }
            match binding.placement.placed {
                Placed::Send => {
                    // Taken by its receiver, which tells of it.
                    if let Some(at) = judged.iter().find(|one| one.placement == binding.placement) {
                        ports.insert(binding.placement.name.clone(), at.clone());
                        continue;
                    }
                    if let Spot::Folder(folder) = &binding.spot {
                        let (seeing, telling) = (folder.clone(), Arc::clone(&arrived));
                        let port = binding.placement.name.clone();
                        let watch = DirectoryWatch::spawn(folder, move || {
                            seen(&seeing, &port, &telling, Instant::now());
                        })
                        .map_err(|error| Error::failed(folder.display().to_string(), error))?;
                        watching.push(watch);
                    }
                    ports.insert(binding.placement.name.clone(), binding.clone());
                }
                Placed::Receive => drops.push(Location {
                    binding: binding.clone(),
                    documents: documents
                        .of(&binding.placement.name, &binding.placement.folded())?
                        .to_vec(),
                    next: 0,
                }),
                Placed::Process => {}
            }
        }
        Ok(Self {
            drops,
            ports,
            unrouted: documents.unrouted().to_vec(),
            documents,
            dropped: BTreeMap::new(),
            arrived,
            came: BTreeMap::new(),
            run: stamp::run_tag(
                u64::try_from(observe::now_unix_nanos() / 1_000_000_000).unwrap_or_default(),
            ),
            judged: judged::Judged::default(),
            activity: Activity::with_capacity(observe::DEFAULT_ITEM_CAPACITY),
            striking: false,
            struck_turn: None,
            send_strike: struck::SendStrike::new(folders),
            held: None,
            _watching: watching,
            next: 0,
            rounds: 0,
            far,
        })
    }

    /// What arrives is recorded in: a new, empty record.
    #[must_use]
    pub fn arrivals() -> Arrived {
        Arc::default()
    }

    /// Whether the fault every fifty seconds strikes: the run's stress
    /// level says (`rotation::leveled`).
    pub fn strike(&mut self, striking: bool) {
        self.striking = striking;
    }

    /// Whether the fault every fifty seconds also strikes a placed Send
    /// Port's folder, the run being one of local processes: each strike
    /// recorded at `record` while it holds (`crate::unwritable`).
    pub fn strikes_send_ports(&mut self, record: PathBuf) {
        self.send_strike.recorded(record);
    }

    /// One round: the next document dropped into each drop — into a folder
    /// written beside it and renamed in, as a producer that means it whole
    /// drops one; onto a far end whole at once — a document no Subscription
    /// takes into the struck one once in its turn, and each Location's
    /// judgment so far recorded beneath it on its node, under `root`.
    pub fn round(&mut self, root: &str, snapshot: &mut Snapshot, now: i64) {
        let seconds = u64::try_from(now / 1_000_000_000).unwrap_or(0);
        let struck = self
            .striking
            .then(|| crate::rotation::struck(self.drops.len(), seconds))
            .flatten();
        if self.striking {
            match self.send_strike.turn(now) {
                Ok(Some(held)) => self.held = Some(held),
                Ok(None) => {}
                Err(problem) => eprintln!("system-test: the Send Port strike: {problem}"),
            }
        } else {
            self.send_strike.lift();
        }
        let mut failed: Vec<(usize, String)> = Vec::new();
        for location in 0..self.drops.len() {
            // The Location's documents lent out for the drop, never copied:
            // `dropping` writes the rest of the rig.
            let place = &mut self.drops[location];
            let documents = std::mem::take(&mut place.documents);
            let at = place.next % documents.len();
            place.next += 1;
            if let Err(problem) = self.dropping(root, location, &documents[at], now) {
                failed.push((location, problem.to_string()));
            }
            self.drops[location].documents = documents;
        }
        let turn = seconds / crate::rotation::PERIOD;
        if let Some(location) = struck.filter(|_| self.struck_turn != Some(turn)) {
            self.struck_turn = Some(turn);
            let index = usize::try_from(turn).unwrap_or(0) % self.unrouted.len().max(1);
            let unrouted = std::mem::take(&mut self.unrouted);
            if let Some(document) = unrouted.get(index)
                && let Err(problem) = self.dropping(root, location, document, now)
            {
                failed.push((location, problem.to_string()));
            }
            self.unrouted = unrouted;
        }
        if self.rounds == 0 {
            self.refusals(root, snapshot, now);
            self.proxied(root, snapshot, now);
        }
        self.rounds += 1;
        self.judge(root, now);
        for (location, place) in self.drops.iter().enumerate() {
            let problems: Vec<&str> = failed
                .iter()
                .filter(|(at, _)| *at == location)
                .map(|(_, problem)| problem.as_str())
                .collect();
            let unrouted = (struck == Some(location)).then(|| {
                self.unrouted
                    .iter()
                    .map(|document| document.stem.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            });
            let scope = delivery(root, &place.binding.placement);
            snapshot.record_health(self.judged.record(
                &scope,
                location,
                (&problems, unrouted.as_deref()),
                now,
            ));
        }
    }

    /// Where the Send Port `port` is placed.
    fn at(&self, port: &str) -> Option<&Placement> {
        self.ports.get(port).map(|binding| &binding.placement)
    }

    /// What was dropped and arrived, as recent items with their from and
    /// to: a run of served nodes' activity (ADR-0032).
    #[must_use]
    pub const fn activity(&self) -> &Activity {
        &self.activity
    }

    /// The far ends carrying the files ended, each by the end of its input
    /// and waited for, as the run ends: their images then go with the
    /// run's. Said in [`Carried::words`] first; nothing is dropped after.
    /// A Send Port's folder a strike holds is given back first.
    ///
    /// # Errors
    ///
    /// As [`Externals::end`]: a far end that did not end.
    pub fn end(&mut self) -> Result<(), Error> {
        self.send_strike.lift();
        self.far.take().map_or(Ok(()), Externals::end)
    }

    /// The judgment so far, in words.
    #[must_use]
    pub fn words(&self) -> String {
        let (delivered, routed) = self.judged.tally();
        let waiting = self
            .dropped
            .values()
            .filter(|dropped| dropped.port.is_some())
            .count();
        let carried = format!(
            "{delivered} of {} carried",
            routed + u64::try_from(waiting).unwrap_or(0)
        );
        match &self.far {
            Some(far) => format!("{carried}; {}", far.words()),
            None => carried,
        }
    }
}

#[cfg(test)]
mod tests;
