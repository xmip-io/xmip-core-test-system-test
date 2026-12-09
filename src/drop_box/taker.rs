//! A receiving node's reading of the drop box, as a node reads what its
//! Receive Locations' far ends hold (`runtime::receiving`): every Party's
//! directory over every protocol on a thread of its own, resting between
//! two receives as a node rests where its `[tuning]` says nothing
//! (`schedule::pace`) — not at all after a receive that took something, its
//! poll interval after one that found nothing, its backoff after one that
//! failed — and stopped as a node's stop stops its Locations
//! (`runtime::stopping`). None waits on the node's round trip, or on
//! another Location.
//!
//! Until 2026-12-06 a node listed every Location once a round, after its
//! round trip, and FTP and FTPS every second round. A brutal round rests two
//! seconds, and the stability check takes a file at the second listing that
//! finds it, so on a test computer of four processors a burst waited up to
//! four rounds, past its grace (open problem 285).

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use observe::{Count, Counted, Snapshot};
use runtime::stopping::Stopping;
use runtime::tuning::Tuning;
use schedule::pace::{Asking, Ended};
use transport::{NodeLocation, NodeStart, Verdict};

use super::DropBox;
use super::far_ends::{PROTOCOLS, Speaking, transport};
use crate::Error;
use crate::parties::Parties;

/// One receiving node reading every Party's directories, each on a thread
/// of its own until the node lets go of it, and what it has taken from
/// each.
#[derive(Debug)]
pub struct Taker {
    /// Each Location's protocol and Party, and the Streams taken from it.
    taken: Vec<(&'static str, String, Arc<AtomicU64>)>,
    stopping: Stopping,
    reading: Vec<JoinHandle<()>>,
}

impl Taker {
    /// The node called `name`, at `node`, reading the drop box every Party
    /// drops into, on a start of its own, drawn as a node draws one
    /// (`runtime::membership::process`).
    #[must_use]
    pub fn new(name: &str, node: &str, drop_box: &DropBox, parties: &Parties) -> Self {
        let start = NodeStart::new(NodeLocation::new(node), runtime::membership::process());
        let stopping = Stopping::default();
        let mut taken = Vec::new();
        let mut reading = Vec::new();
        for protocol in PROTOCOLS {
            for party in parties.names() {
                let location = Location {
                    protocol,
                    party: party.to_string(),
                    taken: Arc::default(),
                    taker: (drop_box.clone(), start.clone(), name.to_string()),
                };
                taken.push((protocol, party.to_string(), Arc::clone(&location.taken)));
                let stopping = stopping.clone();
                reading.push(std::thread::spawn(move || location.read(&stopping)));
            }
        }
        Self {
            taken,
            stopping,
            reading,
        }
    }

    /// Record at `<node>/drop-box/<protocol>/<party>` the Streams this node
    /// has taken from each Location so far.
    pub fn take(&self, node: &str, snapshot: &mut Snapshot, now: i64) {
        for (protocol, party, taken) in &self.taken {
            snapshot.record_count(Count {
                scope: format!("{node}/drop-box/{protocol}/{party}"),
                counted: Counted::Streams,
                value: taken.load(Ordering::Relaxed),
                window_start_unix_nanos: now,
                window_end_unix_nanos: now,
                observed_unix_nanos: now,
            });
        }
    }

    /// Every Location stopped, as a node's stop stops them, and each
    /// waited for.
    ///
    /// # Errors
    ///
    /// The first Location whose thread panicked, in its panic's words; the
    /// rest are waited for all the same.
    pub fn stop(mut self) -> Result<(), Error> {
        self.stopping.raise();
        let mut stopped = Ok(());
        for reading in self.reading.drain(..) {
            if let Err(thrown) = reading.join()
                && stopped.is_ok()
            {
                stopped = Err(Error::panicked("a drop box Location", &*thrown));
            }
        }
        stopped
    }
}

impl Drop for Taker {
    /// Every Location told to stop, as a node's stop tells them, never
    /// waited for: [`Taker::stop`] waits.
    fn drop(&mut self) {
        self.stopping.raise();
    }
}

/// One Party's directory over one protocol, as its thread reads it.
struct Location {
    protocol: &'static str,
    party: String,
    taken: Arc<AtomicU64>,
    /// The drop box, the node's start, and the name the node signs what it
    /// takes with.
    taker: (DropBox, NodeStart, String),
}

impl Location {
    /// Receive until `stopping` is raised, each rest measured from when the
    /// receive before it began.
    fn read(self, stopping: &Stopping) {
        let pace = Tuning::default().pace();
        let mut speaking = None;
        while !stopping.raised() {
            let began = Instant::now();
            let ended = self.receive(&mut speaking);
            if stopping.wait(pace.rest(Asking::Polled, ended, began.elapsed())) {
                break;
            }
        }
    }

    /// One receive: what the far end hands this node, each accepted and
    /// signed; the transport built once its far end says where it listens.
    fn receive(&self, speaking: &mut Option<Speaking>) -> Ended {
        let (drop_box, start, name) = &self.taker;
        if speaking.is_none() {
            *speaking =
                transport(drop_box, self.protocol, &self.party, Some(start)).and_then(Result::ok);
        }
        let Some(Ok(arrived)) = speaking.as_ref().map(|one| one.receive()) else {
            return Ended::Mendable;
        };
        if arrived.is_empty() {
            return Ended::Nothing;
        }
        for one in arrived {
            let (origin, mut body, acknowledgement) = one.into_parts();
            let file = origin
                .split('?')
                .next()
                .and_then(|path| path.rsplit('/').next())
                .unwrap_or_default();
            let mut bytes = Vec::new();
            let read = body.read_to_end(&mut bytes).is_ok();
            drop(body);
            let verdict = if read {
                Verdict::Accepted
            } else {
                Verdict::Failed
            };
            if acknowledgement.acknowledge(verdict).is_ok() && read {
                let signed = drop_box.won(self.protocol, &self.party, file);
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "a sign not written is a file the judge finds never taken, \
                              which it reports"
                )]
                let _ = std::fs::create_dir_all(&signed)
                    .and_then(|()| std::fs::write(signed.join(name), b""));
                self.taken.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ended::Found
    }
}
