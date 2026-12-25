//! Where Carried drops and reads, and what arrived there: a folder of the
//! run's on this computer, or the address a Receive Location listens at on
//! its node; each arrival recorded once, by the Send Port whose spot it
//! reached. How a
//! file is dropped into a folder and what a folder holds whole are said
//! here once, for the rig and the far ends outside the cluster
//! (`crate::external`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use configure::placed::Placement;
use node::artifact::{self, ArtifactKind};
use xcore::lock::{Locked, Waited};

/// Each file arrived, by name and Send Port, with the time when
/// it was first seen whole there.
pub type Arrived = Arc<Arrivals>;

/// Wake the final verifier on arrivals, including ones reported by remote receivers.
#[derive(Default, Debug)]
pub struct Arrivals {
    pub(super) files: Mutex<BTreeMap<(String, String), Instant>>,
    changed: Condvar,
}

impl Arrivals {
    /// Wait for a named delivery and report the Send Port that received it.
    #[must_use]
    pub fn port_by(&self, name: &str, deadline: Instant) -> Option<String> {
        let mut files = self.files.locked();
        loop {
            if let Some((_, port)) = files.keys().find(|(file, _)| file == name) {
                return Some(port.clone());
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            (files, _) = self.changed.waited_for(files, left);
        }
    }

    #[cfg(test)]
    pub(crate) fn contains_file(&self, name: &str) -> bool {
        self.files.locked().keys().any(|(file, _)| file == name)
    }

    pub(crate) fn record(&self, name: String, port: String, at: Instant) {
        self.files.locked().entry((name, port)).or_insert(at);
        self.changed.notify_all();
    }

    pub(super) fn wait(&self, limit: std::time::Duration) {
        let files = self.files.locked();
        if files.is_empty() {
            drop(self.changed.waited_for(files, limit));
        }
    }
}

/// Where a placed Location takes its files from, or a Send Port puts them.
#[derive(Clone, Debug)]
pub enum Spot {
    /// A folder on this computer.
    Folder(PathBuf),
    /// The address a Receive Location listens at on its node, which the
    /// far ends on virtual machines of their own push to.
    Listening(String),
}

/// One Receive Location, Send Port or Work Process placed, and its spot: a
/// Work Process's, which the rig never makes or reads, its node's alone.
#[derive(Clone, Debug)]
pub struct Binding {
    pub placement: Placement,
    pub spot: Spot,
}

/// A placed Location or Port as a person reads it: its name and its node.
pub(super) fn placed_name(placement: &Placement) -> String {
    format!("{} [{}]", placement.name, placement.node)
}

/// The scope of a placed Receive Location on its node, beneath `root`, as
/// its node publishes it: by kind and name, beneath its Receive Port where
/// its design names one (ADR-0027, amendment 2026-12-09).
pub(super) fn located(root: &str, placement: &Placement) -> String {
    let node = format!("{root}/node/{}", placement.node);
    let within = match &placement.port {
        Some(port) => artifact::beneath(&node, ArtifactKind::ReceivePort, port),
        None => node,
    };
    artifact::beneath(&within, ArtifactKind::ReceiveLocation, &placement.name)
}

/// The scope of a placed Send Port on its node, beneath `root`, by kind
/// and name.
pub(super) fn port_located(root: &str, placement: &Placement) -> String {
    let node = format!("{root}/node/{}", placement.node);
    artifact::beneath(&node, ArtifactKind::SendPort, &placement.name)
}

/// Where a Receive Location's verdict is published: beneath it, on the node
/// it is placed on.
#[must_use]
pub fn delivery(root: &str, placement: &Placement) -> String {
    format!("{}/delivery", located(root, placement))
}

/// Every file whole in `folder` — none a send is still writing — recorded
/// where it was not, as arrived at `port`, at `now`.
pub(super) fn seen(folder: &Path, port: &str, arrived: &Arrived, now: Instant) {
    // The folder read first: the record is held for the entries alone.
    let names = whole(folder);
    if names.is_empty() {
        return;
    }
    let mut files = arrived.files.locked();
    for name in names {
        files.entry((name, port.to_string())).or_insert(now);
    }
    drop(files);
    arrived.changed.notify_one();
}

/// The name of every file whole in `folder`: none a send is still writing,
/// which goes by a name of the send's own until it is kept. What a Send
/// Port's folder holds as delivered, for the rig and a far end alike.
pub(crate) fn whole(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.contains(".xmip-"))
        .collect()
}

/// `bytes` dropped into `folder` as `name` as a producer that means it whole
/// drops a file: written beside the folder and renamed in, so a Receive
/// Location never takes half of it. The one way the System Tests drop a
/// file, the rig's own and a far end's.
///
/// # Errors
///
/// Where it cannot be written or renamed.
pub(crate) fn put(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let beside = folder.with_extension("beside");
    std::fs::create_dir_all(&beside)?;
    std::fs::write(beside.join(name), bytes)?;
    std::fs::rename(beside.join(name), folder.join(name))
}

/// The bytes of the file `name` at `spot`, where it is there, taken off it
/// as the Party it was delivered to takes it: what a spot holds never grows
/// with the run's age.
pub(super) fn taken(spot: &Spot, name: &str) -> Option<Vec<u8>> {
    match spot {
        Spot::Folder(folder) => {
            let path = folder.join(name);
            let bytes = std::fs::read(&path).ok();
            #[expect(
                clippy::let_underscore_must_use,
                reason = "a file not taken off stays where it arrived, recorded once all the same"
            )]
            let _ = std::fs::remove_file(&path);
            bytes
        }
        // A Send Port never listens: nothing arrives there to take.
        Spot::Listening(_) => None,
    }
}
