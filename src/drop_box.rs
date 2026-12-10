//! The Parties' drop box: bursts of files dropped into Receive Locations
//! every receiving node reads, over file, FTP, FTPS and SFTP, each file
//! taken by exactly one of them (ADR-0024; ADR-0028, amendment 2026-10-13).
//!
//! The owner, 2026-10-13: *induce multiple files for FILE and (S)FTP(S) so I
//! can see that it holds up*, and *only one Rn should win.* Each Party has
//! one directory per protocol, shared by every receiving node: its own under
//! the drop box for file, and a server of its own for FTP, FTPS and SFTP,
//! which the roll stands up (`far_ends.rs`). Every so many rounds the roll
//! drops a burst of [`BURST`] files for each Party over each protocol,
//! through that transport's own send. Every node that declared receive
//! reads every Party's directories through the same transports' receive,
//! each on a thread of its own at a node's pace (`taker.rs`), whose claim is
//! the file family's turn and rename (ADR-0024, amendments 2026-09-26 and
//! 2026-10-13): whichever node's rename succeeds has the file, and no other
//! can. The winner accepts it — the file is consumed — and signs it,
//! `won/<protocol>/<party>/<file>/<node>`. The roll judges every file once
//! its [`GRACE`] has passed and a node signed it, or once [`LONGEST`] has
//! passed and none did (`judged.rs`), per protocol.
//!
//! What is dropped is the roll's record, `dropped/<protocol>/<party>/<file>`;
//! what a node took is its own count, `<node>/drop-box/<protocol>/<party>`,
//! so the board shows the split between the receiving nodes Location by
//! Location.

mod far_ends;
mod judged;
mod taker;

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use observe::{Health, Snapshot};

pub use far_ends::{FarEnds, PROTOCOLS};
use far_ends::{Speaking, bursts_every, transport};
pub use judged::Judged;
pub use taker::Taker;

use crate::Error;
use crate::parties::Parties;

/// Files each Party drops at once, over each protocol.
pub const BURST: usize = 8;

/// How long a dropped file may wait to be taken in time: ample beside the
/// rest a node takes between two polls of a Location, whose second listing
/// takes a finished file (`taker.rs`; `schedule::pace::RECEIVE_POLL`).
pub const GRACE: Duration = Duration::from_secs(10);

/// How long a dropped file no node has taken is waited for before it is
/// judged never taken: a file taken before is late.
pub const LONGEST: Duration = Duration::from_secs(60);

/// The drop box under a cluster's shared directory.
#[derive(Clone, Debug)]
pub struct DropBox {
    root: PathBuf,
}

impl DropBox {
    /// The drop box of the cluster sharing `shared`.
    #[must_use]
    pub fn at(shared: &Path) -> Self {
        Self {
            root: shared.join("drop-box"),
        }
    }

    /// The file Receive Location the Party called `party` drops into.
    #[must_use]
    pub fn location(&self, party: &str) -> PathBuf {
        self.root.join("in").join("file").join(party)
    }

    fn servers(&self) -> PathBuf {
        self.root.join("servers")
    }

    /// Where the `protocol` server of the Party called `party` says it
    /// listens.
    fn address(&self, protocol: &str, party: &str) -> PathBuf {
        self.servers().join(format!("{protocol}-{party}"))
    }

    /// The password the `protocol` server of the Party called `party`
    /// admits the Party with, minted as it started: the run's own, for the
    /// nodes it starts in processes of their own to present.
    fn secret(&self, protocol: &str, party: &str) -> PathBuf {
        self.servers().join(format!("{protocol}-{party}.secret"))
    }

    /// The anchor an FTPS client trusts the servers' certificate by.
    fn anchor(&self) -> PathBuf {
        self.servers().join("anchor.pem")
    }

    fn dropped(&self, protocol: &str, party: &str) -> PathBuf {
        self.root.join("dropped").join(protocol).join(party)
    }

    fn won(&self, protocol: &str, party: &str, file: &str) -> PathBuf {
        self.root.join("won").join(protocol).join(party).join(file)
    }
}

/// The roll's side: the far ends, every so many rounds a burst dropped for
/// every Party over every protocol, every file past its grace judged, and
/// the judgment recorded.
pub struct Dropping {
    drop_box: DropBox,
    far_ends: Result<FarEnds, Error>,
    /// Each Party's sending transport by protocol, kept so a server's
    /// connection carries every burst.
    senders: BTreeMap<(String, String), Speaking>,
    judged: BTreeMap<&'static str, Judged>,
    round: u64,
}

impl fmt::Debug for Dropping {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Dropping")
            .field("drop_box", &self.drop_box)
            .field("far_ends", &self.far_ends)
            .field("senders", &self.senders.keys())
            .field("judged", &self.judged)
            .field("round", &self.round)
            .finish()
    }
}

impl Dropping {
    /// The roll's drop box under the cluster's `shared` directory, and its
    /// far ends started.
    #[must_use]
    pub fn new(shared: &Path) -> Self {
        let drop_box = DropBox::at(shared);
        let far_ends = FarEnds::start(&drop_box, &Parties::configured().names());
        Self {
            drop_box,
            far_ends,
            senders: BTreeMap::new(),
            judged: PROTOCOLS.map(|one| (one, Judged::default())).into(),
            round: 0,
        }
    }

    /// Drop the bursts due in `round`, each recorded as dropped before it
    /// is dropped.
    ///
    /// # Errors
    /// A file that could not be sent or recorded, in words.
    pub fn drop_burst(&mut self, parties: &Parties, round: u64) -> Result<usize, Error> {
        let mut dropped = 0;
        for protocol in PROTOCOLS {
            if !(round - 1).is_multiple_of(bursts_every(protocol)) {
                continue;
            }
            for name in parties.names() {
                let record = self.drop_box.dropped(protocol, name);
                std::fs::create_dir_all(&record).map_err(Error::of)?;
                std::fs::create_dir_all(self.drop_box.location(name)).map_err(Error::of)?;
                let into = match self.senders.entry((protocol.to_string(), name.to_string())) {
                    Entry::Occupied(built) => built.into_mut(),
                    Entry::Vacant(unbuilt) => unbuilt.insert(
                        transport(&self.drop_box, protocol, name, None).ok_or_else(|| {
                            Error::refused(format!("{protocol} for {name}: no server"))
                        })??,
                    ),
                };
                for one in 0..BURST {
                    let file = format!("{round:010}-{one:02}.txt");
                    std::fs::write(record.join(&file), b"").map_err(Error::of)?;
                    let body = format!("{name} dropped {file} over {protocol}");
                    into.send(&file, body.as_bytes()).map_err(|error| {
                        Error::failed(format!("{protocol}: {name}: {file}"), error)
                    })?;
                    dropped += 1;
                }
            }
        }
        Ok(dropped)
    }

    /// Drop this round's bursts, judge what is due, and record each
    /// protocol's judgment at `<root>/drop-box/<protocol>` — a drop that
    /// failed, in its words.
    pub fn round(&mut self, root: &str, snapshot: &mut Snapshot, now: i64) {
        self.round += 1;
        let parties = Parties::configured();
        let dropped = match &self.far_ends {
            Ok(_) => self.drop_burst(parties, self.round),
            Err(why) => Err(Error::refused(format!(
                "the drop box's servers did not start: {why}"
            ))),
        };
        let at = system_time(now);
        for (protocol, judged) in &mut self.judged {
            judged.judge(&self.drop_box, protocol, parties, at);
            let mut record = judged.record(root, protocol, now);
            if let Err(why) = &dropped {
                record.health = Health::Done;
                record.evidence = format!("a burst was not dropped: {why}; {}", record.evidence);
            }
            snapshot.record_health(record);
        }
    }

    /// The judgment so far, protocol by protocol, in words.
    #[must_use]
    pub fn words(&self) -> String {
        self.judged
            .iter()
            .map(|(protocol, judged)| format!("{protocol}: {}", judged.words()))
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// The far ends ended and waited for, as the run ends: nothing is
    /// dropped after.
    ///
    /// # Errors
    /// A far end whose accepting thread panicked, in words.
    pub fn end(&mut self) -> Result<(), Error> {
        self.far_ends.as_mut().map_or(Ok(()), FarEnds::stop)
    }
}

/// `now`, in unix nanoseconds as the estate's one clock says it
/// (`observe::now_unix_nanos`), as the system time a file's record is
/// written at.
fn system_time(now: i64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_nanos(u64::try_from(now).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::{cluster_root, declaring, scratch, test_cluster};
    use observe::Counted;
    use std::time::Instant;

    /// Two receiving nodes race for every Party's bursts over every
    /// protocol, every Location of each on a thread of its own, until every
    /// file is taken; every file has one winner, taken in its grace.
    #[test]
    fn two_receivers_racing_take_every_file_exactly_once_over_every_protocol() {
        let shared = scratch("drop-box");
        let parties = Parties::configured();
        let mut dropping = Dropping::new(&shared);
        assert!(
            dropping.far_ends.is_ok(),
            "{:?}",
            dropping.far_ends.as_ref().err()
        );
        let cluster = test_cluster();
        let [first, second, ..] = declaring(&cluster, "sending")[..] else {
            panic!("the test cluster has two nodes of a kind at least");
        };
        // The nodes read before anything is dropped, as in a roll, each
        // file directory there for them: a file's time is from its drop to
        // its take, not the other drops' too.
        for name in parties.names() {
            std::fs::create_dir_all(dropping.drop_box.location(name)).expect("a directory");
        }
        let racing: Vec<(String, Taker)> = [first, second]
            .map(|name| {
                let node = format!("{}/node/{name}", cluster_root());
                let taker = Taker::new(name, &node, &dropping.drop_box, parties);
                (node, taker)
            })
            .into();
        // The first round drops over every protocol, the second over file
        // alone: the servers' bursts are paced.
        let dropped = dropping.drop_burst(parties, 1).expect("dropped")
            + dropping.drop_burst(parties, 2).expect("dropped");
        let per_protocol = BURST * parties.all().len();
        assert_eq!(dropped, (PROTOCOLS.len() + 1) * per_protocol);
        assert!(bursts_every("ftp") > 1 && bursts_every("file") == 1);

        let took = || {
            racing
                .iter()
                .map(|(node, taker)| {
                    let mut snapshot = Snapshot::new();
                    taker.take(node, &mut snapshot, 1);
                    snapshot
                        .measure(&format!("{node}/drop-box"), Counted::Streams)
                        .map_or(0, |count| count.value)
                })
                .sum::<u64>()
        };
        let until = Instant::now() + GRACE;
        while took() < dropped as u64 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(took(), dropped as u64);
        for (_, taker) in racing {
            taker.stop().expect("every Location should stop");
        }

        let later = system_time(observe::now_unix_nanos()) + 2 * GRACE;
        let mut files = 0;
        for protocol in PROTOCOLS {
            let mut judged = Judged::default();
            judged.judge(&dropping.drop_box, protocol, parties, later);
            assert!(judged.in_time(), "{protocol}: {}", judged.words());
            assert!(
                judged
                    .words()
                    .starts_with("every file taken by exactly one receiving node: "),
                "{}",
                judged.words()
            );
            files += judged.files;
        }
        assert_eq!(files, dropped as u64);
        drop(dropping);
    }
}
