//! What one far end does, as `xmip-system-test-external` runs it
//! (`src/bin/external.rs`), and the lines it and the roll say to each other,
//! each written and read here alone.
//!
//! - **A sender** reads an [`Order`] a line — the bytes to send, the
//!   Receive Location's folder and the name it goes by — drops it there as a
//!   producer that means it whole does, written beside it and renamed in
//!   (`carried::spot::put`, the one way the System Tests drop a file), and
//!   answers each with an [`Answer`].
//! - **A receiver** watches the folders of the Send Ports it is given and,
//!   as each whole file appears there (`carried::spot::whole`), moves it into
//!   a folder of its own, as a Party takes what it is delivered, and says
//!   an [`Arrival`]: the Send Port, the file and when. Told, never looking on
//!   a timer.
//!
//! Each says [`READY`] once it can work, and ends when its input does,
//! saying how many files it carried.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use runtime::directory_watch::DirectoryWatch;
use xcore::lock::Locked;

use super::firewall::Guard;
use crate::Error;
use crate::carried::{Arrived, spot};

/// One file a sender is to drop: its bytes, stamped by the rig
/// (`crate::carried`), where it goes — a Receive Location's folder on this
/// computer, or the address a Receive Location listens at on its node — the
/// name it goes by in a folder, and the node the Location is placed on and
/// its path, which the firewall lets through or refuses
/// (`crate::external::firewall`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub bytes: Vec<u8>,
    pub to: String,
    pub name: String,
    pub node: String,
    pub path: String,
}

/// One Send Port a receiver takes from: its name, its folder, and the node
/// it is placed on and its path, which the firewall lets through or refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub name: String,
    pub folder: PathBuf,
    pub node: String,
    pub path: String,
}

impl Order {
    /// The order as one line: its five parts, tab-separated, the bytes in
    /// Base64.
    ///
    /// # Errors
    ///
    /// Where a part holds a tab or a line break, which no line can carry.
    pub fn line(&self) -> Result<String, Error> {
        // Base64 holds neither; the four texts are looked at.
        let texts = [&self.to, &self.name, &self.node, &self.path];
        if let Some(part) = texts
            .into_iter()
            .find(|part| part.contains(['\t', '\n', '\r']))
        {
            return Err(Error::refused(format!(
                "{part} cannot be ordered on one line"
            )));
        }
        Ok(format!(
            "{}\t{}\t{}\t{}\t{}",
            codec::base64::encode(&self.bytes),
            self.to,
            self.name,
            self.node,
            self.path
        ))
    }

    /// The order a line says, if it says one.
    #[must_use]
    pub fn read(line: &str) -> Option<Self> {
        let mut parts = line.split('\t');
        let (bytes, to, name) = (parts.next()?, parts.next()?, parts.next()?);
        let (node, path) = (parts.next()?, parts.next()?);
        let bytes = codec::base64::decode(bytes).ok()?;
        parts.next().is_none().then(|| Self {
            bytes,
            to: to.to_string(),
            name: name.to_string(),
            node: node.to_string(),
            path: path.to_string(),
        })
    }

    /// The order carried out: its bytes pushed over HTTP to the address a
    /// listening Receive Location takes them at, Xmip's own send, or dropped
    /// whole into a folder (`carried::spot::put`); when it was dropped, in
    /// nanoseconds since the epoch — as the push began, or as the file was
    /// renamed in.
    ///
    /// # Errors
    ///
    /// The push or the drop refused, in words.
    pub fn carried(&self) -> Result<i64, Error> {
        if self.to.starts_with("http://") || self.to.starts_with("https://") {
            use transport::Transport as _;
            let began = observe::now_unix_nanos();
            transport_http::HttpTransport::new("0.0.0.0:0")
                .send(&self.to, &self.bytes)
                .map_err(Error::of)?;
            return Ok(began);
        }
        spot::put(Path::new(&self.to), &self.name, &self.bytes).map_err(Error::of)?;
        Ok(observe::now_unix_nanos())
    }
}

/// What a sender says of an order: dropped, and when, in nanoseconds since
/// the Unix epoch, the moment it was renamed in; or failed and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Dropped(String, i64),
    Failed(String, String),
}

impl Answer {
    /// The answer as one line.
    #[must_use]
    pub fn line(&self) -> String {
        match self {
            Self::Dropped(name, at) => format!("dropped\t{name}\t{at}"),
            Self::Failed(name, problem) => {
                format!(
                    "failed\t{name}\t{}",
                    problem.replace(['\t', '\n', '\r'], " ")
                )
            }
        }
    }

    /// The answer a line says, if it says one.
    #[must_use]
    pub fn read(line: &str) -> Option<Self> {
        let mut parts = line.splitn(3, '\t');
        match (parts.next()?, parts.next()?, parts.next()) {
            ("dropped", name, Some(at)) => Some(Self::Dropped(name.to_string(), at.parse().ok()?)),
            ("failed", name, Some(problem)) => {
                Some(Self::Failed(name.to_string(), problem.to_string()))
            }
            _ => None,
        }
    }
}

/// What a receiver says of a file it took: the Send Port it arrived at, its
/// name, when it was taken, in nanoseconds since the Unix epoch, and — from
/// a receiver on a machine of its own, where the roll cannot look — its
/// bytes; none from one on this computer, whose folder the roll reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub port: String,
    pub name: String,
    pub at_unix_nanos: i64,
    pub bytes: Vec<u8>,
}

impl Arrival {
    /// The arrival as one line, its bytes in Base64 where it carries them.
    #[must_use]
    pub fn line(&self) -> String {
        Self::line_of(&self.port, &self.name, self.at_unix_nanos, &self.bytes)
    }

    /// The arrival of `name` at `port`, taken `at_unix_nanos`, carrying
    /// `bytes`, as one line, never held as an [`Arrival`] of its own: as
    /// [`Arrival::line`].
    #[must_use]
    pub fn line_of(port: &str, name: &str, at_unix_nanos: i64, bytes: &[u8]) -> String {
        if bytes.is_empty() {
            return format!("arrived\t{port}\t{name}\t{at_unix_nanos}");
        }
        format!(
            "arrived\t{port}\t{name}\t{at_unix_nanos}\t{}",
            codec::base64::encode(bytes)
        )
    }

    /// The arrival a line says, if it says one.
    #[must_use]
    pub fn read(line: &str) -> Option<Self> {
        let mut parts = line.split('\t');
        if parts.next()? != "arrived" {
            return None;
        }
        let (port, name, at) = (parts.next()?, parts.next()?, parts.next()?.parse().ok()?);
        let bytes = match parts.next() {
            Some(encoded) => codec::base64::decode(encoded).ok()?,
            None => Vec::new(),
        };
        parts.next().is_none().then(|| Self {
            port: port.to_string(),
            name: name.to_string(),
            at_unix_nanos: at,
            bytes,
        })
    }

    /// The arrival recorded in `arrived` where its file is not yet there, at
    /// the instant it was taken.
    pub fn told(self, arrived: &Arrived) {
        let at = instant_of(self.at_unix_nanos);
        arrived.locked().entry(self.name).or_insert((self.port, at));
    }
}

/// The instant `unix_nanos` says, read on this computer's clock as a far end
/// stamped it: as long before now as the clock says. A drop and an arrival
/// are each timed where they happen, in the far end that did it, so the
/// time between them is not the roll's to delay.
#[must_use]
pub fn instant_of(unix_nanos: i64) -> Instant {
    let ago = observe::now_unix_nanos().saturating_sub(unix_nanos);
    let ago = Duration::from_nanos(u64::try_from(ago).unwrap_or_default());
    Instant::now().checked_sub(ago).unwrap_or_else(Instant::now)
}

/// What a far end says once it can work, the first thing it says.
pub const READY: &str = "ready";

/// A sender: [`READY`] said, then each [`Order`] read from `input` dropped
/// and answered on `output`, until `input` ends; how many it dropped. Behind
/// `guard`, an order the firewall refuses is answered failed in its words.
pub fn sending(input: impl BufRead, output: &mut impl Write, guard: Option<&Guard<'_>>) -> u64 {
    sending_each(input.lines().map_while(Result::ok), output, guard)
}

/// A sender over `lines`, wherever they are read from — a process's input,
/// or a session on a machine of its own (`serving.rs`), where the machine's
/// own firewall stands and `guard` is none: as [`sending`].
pub(crate) fn sending_each(
    lines: impl Iterator<Item = String>,
    output: &mut impl Write,
    guard: Option<&Guard<'_>>,
) -> u64 {
    let mut dropped = 0;
    if writeln!(output, "{READY}")
        .and_then(|()| output.flush())
        .is_err()
    {
        return dropped;
    }
    for line in lines {
        let Some(order) = Order::read(&line) else {
            continue;
        };
        let carried = guard
            .map_or(Ok(()), |guard| guard.dropping(&order))
            .and_then(|()| order.carried());
        let answer = match carried {
            Ok(at) => {
                dropped += 1;
                Answer::Dropped(order.name, at)
            }
            Err(problem) => Answer::Failed(order.name, problem.to_string()),
        };
        if writeln!(output, "{}", answer.line())
            .and_then(|()| output.flush())
            .is_err()
        {
            break;
        }
    }
    dropped
}

/// A receiver: the folder of each of `ports` watched, then what each holds
/// already taken and [`READY`] said, and each whole file that appears there
/// moved into `into` and said as an [`Arrival`] on `output`, until `input`
/// ends; how many it took. Behind `guard`, a port the firewall refuses is
/// never watched, and said failed in its words once ready.
///
/// # Errors
///
/// Where a folder cannot be made or watched, in words.
pub fn receiving(
    into: &Path,
    ports: &[Port],
    input: impl BufRead,
    output: impl Write + Send + 'static,
    guard: Option<&Guard<'_>>,
) -> Result<u64, Error> {
    std::fs::create_dir_all(into)
        .map_err(|error| Error::failed(into.display().to_string(), error))?;
    let output = Arc::new(Mutex::new(output));
    let taken = Arc::new(AtomicU64::new(0));
    let mut watching = Vec::new();
    let mut refused = Vec::new();
    for Port {
        name: port, folder, ..
    } in ports.iter().filter(|port| {
        let taking = guard.map_or(Ok(()), |guard| guard.taking(port));
        taking
            .map_err(|said| refused.push(Answer::Failed(port.name.clone(), said.to_string())))
            .is_ok()
    }) {
        std::fs::create_dir_all(folder)
            .map_err(|error| Error::failed(folder.display().to_string(), error))?;
        let taking = Arc::new(Taking {
            port: port.clone(),
            folder: folder.clone(),
            into: into.to_path_buf(),
            output: Arc::clone(&output),
            taken: Arc::clone(&taken),
        });
        // Watched first, then looked in once: a file that arrives between
        // the two is taken either way.
        let watched = Arc::clone(&taking);
        let watch = DirectoryWatch::spawn(folder, move || watched.took())
            .map_err(|error| Error::failed(folder.display().to_string(), error))?;
        watching.push(watch);
        taking.took();
    }
    said(&output, READY).map_err(|error| Error::failed("could not say it is ready", error))?;
    for answer in &refused {
        said(&output, &answer.line())
            .map_err(|error| Error::failed("could not say what was refused", error))?;
    }
    for _ in input.lines().map_while(Result::ok) {}
    drop(watching);
    Ok(taken.load(Ordering::Relaxed))
}

/// One Send Port's folder a receiver takes from.
struct Taking<W> {
    port: String,
    folder: PathBuf,
    into: PathBuf,
    output: Arc<Mutex<W>>,
    taken: Arc<AtomicU64>,
}

impl<W: Write> Taking<W> {
    /// Every whole file in the folder moved into the receiver's own and
    /// said; one that does not move yet is taken at the folder's next word.
    fn took(&self) {
        for name in spot::whole(&self.folder) {
            if std::fs::rename(self.folder.join(&name), self.into.join(&name)).is_err() {
                continue;
            }
            self.taken.fetch_add(1, Ordering::Relaxed);
            let arrival = Arrival::line_of(&self.port, &name, observe::now_unix_nanos(), &[]);
            #[expect(
                clippy::let_underscore_must_use,
                reason = "an output that fails is a roll that has ended: no one is left to \
                          tell, and the file is in the receiver's folder all the same"
            )]
            let _ = said(&self.output, &arrival);
        }
    }
}

/// `line` said on the far end's `output`, one line, flushed: the output's
/// lock is its one writer, held for the line alone.
///
/// # Errors
///
/// Where the output takes no more.
pub(crate) fn said<W: Write>(output: &Mutex<W>, line: &str) -> std::io::Result<()> {
    let mut output = output.locked();
    writeln!(output, "{line}")?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;
    use crate::support::{scratch, test_cluster};

    /// The test cluster's node declaring `role` alone.
    fn node(role: &str) -> String {
        test_cluster().with_role(role).name.clone()
    }

    #[test]
    fn each_line_reads_back_as_written_and_a_stranger_reads_as_nothing() {
        let receiving = node("receiving");
        let order = Order {
            bytes: b"UNB+UNOC:3+A+B+261111:0905+R0001'\n".to_vec(),
            to: "drop/sales".to_string(),
            name: "orders-1-7.edi".to_string(),
            node: receiving.clone(),
            path: "sales".to_string(),
        };
        assert_eq!(Order::read(&order.line().expect("a line")), Some(order));
        for answer in [
            Answer::Dropped("x.edi".to_string(), 42),
            Answer::Failed("x.edi".to_string(), "no room".to_string()),
        ] {
            assert_eq!(Answer::read(&answer.line()), Some(answer));
        }
        let arrival = Arrival {
            port: "Sales orders to ERP".to_string(),
            name: "x.edi".to_string(),
            at_unix_nanos: 42,
            bytes: Vec::new(),
        };
        assert_eq!(Arrival::read(&arrival.line()), Some(arrival.clone()));
        let carrying = Arrival {
            bytes: b"UNB+UNOC:3'".to_vec(),
            ..arrival
        };
        assert_eq!(Arrival::read(&carrying.line()), Some(carrying));
        assert_eq!(Arrival::read("dropped\tx.edi"), None);
        assert_eq!(Answer::read("arrived\ta\tb\t1"), None);
        let tabbed = Order {
            name: "a\tb".to_string(),
            ..Order::read(&format!("VU5C\tf\tn\t{receiving}\tp")).expect("an order")
        };
        assert!(tabbed.line().is_err(), "no part carries a tab");
        assert_eq!(
            Order::read("VU5C\tf\tn"),
            None,
            "an order names its node and path"
        );
    }

    /// A sender drops what it is handed whole, a receiver takes it where it
    /// arrives and says so, each told by its folder, and each ends with its
    /// input: the two far ends over two folders, in this process.
    #[test]
    fn a_sender_drops_whole_and_a_receiver_takes_what_arrives_and_says_so() {
        let base = scratch("external");
        let (dropping, out, into) = (base.join("drop"), base.join("out"), base.join("taken"));
        // The Receive Location's folder is there, as the run makes it.
        std::fs::create_dir_all(&dropping).expect("the Receive Location's folder");
        let order = Order {
            bytes: b"UNA:+.? 'UNB+UNOC:3".to_vec(),
            to: dropping.display().to_string(),
            name: "orders-0.edi".to_string(),
            node: node("receiving"),
            path: "drop".to_string(),
        };
        let mut answered = Vec::new();
        let dropped = sending(
            format!("{}\n", order.line().expect("a line")).as_bytes(),
            &mut answered,
            None,
        );
        assert_eq!(dropped, 1);
        let answered = String::from_utf8(answered).expect("text");
        let mut lines = answered.lines();
        assert_eq!(lines.next(), Some(READY), "ready first");
        let before = observe::now_unix_nanos();
        assert_matches!(
            lines.next().and_then(Answer::read),
            Some(Answer::Dropped(name, at)) if name == order.name && at <= before,
            "dropped, saying when"
        );
        let bytes = std::fs::read(dropping.join(&order.name)).expect("dropped whole");

        let said = Arc::new(Mutex::new(Vec::new()));
        let (ending, ended) = std::sync::mpsc::channel::<()>();
        let ports = vec![Port {
            name: "Sales orders to ERP".to_string(),
            folder: out.clone(),
            node: node("sending"),
            path: "sales-orders-to-erp".to_string(),
        }];
        let (into_too, said_too) = (into.clone(), Arc::clone(&said));
        let receiver = std::thread::spawn(move || {
            let input = std::io::BufReader::new(Stopping(ended));
            receiving(&into_too, &ports, input, Shared(said_too), None).expect("receiving")
        });
        let said_now = || String::from_utf8(said.lock().expect("said").clone()).expect("text");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !said_now().starts_with(READY) {
            assert!(Instant::now() < deadline, "never ready");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::fs::write(out.join(&order.name), &bytes).expect("delivered");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !into.join(&order.name).is_file() {
            assert!(Instant::now() < deadline, "never taken");
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(ending);
        assert_eq!(crate::support::joined(receiver.join()), 1);
        let said = said_now();
        let arrival = said.lines().find_map(Arrival::read).expect("an arrival");
        assert_eq!(
            (arrival.port.as_str(), arrival.name.as_str()),
            ("Sales orders to ERP", "orders-0.edi")
        );
        assert_eq!(std::fs::read(into.join(&order.name)).expect("taken"), bytes);
        assert!(
            !std::fs::exists(out.join(&order.name)).expect("the folder should read"),
            "taken off the Send Port's folder"
        );
    }

    /// An input that ends once its sender is dropped.
    struct Stopping(std::sync::mpsc::Receiver<()>);

    impl std::io::Read for Stopping {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            match self.0.recv() {
                Err(std::sync::mpsc::RecvError) => Ok(0),
                Ok(()) => Err(std::io::Error::other(
                    "nothing should be sent: the sender's drop ends it",
                )),
            }
        }
    }

    /// An output the test reads after.
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.locked().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
}
