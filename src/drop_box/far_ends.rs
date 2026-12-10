//! The drop box's far ends, one remote directory per Party per protocol,
//! and the transport each side speaks to it with (ADR-0024 and ADR-0028,
//! amendments 2026-10-13).
//!
//! The owner, 2026-10-13: *induce multiple files for FILE and (S)FTP(S)*.
//! The roll stands up an FTP, an FTPS and an SFTP server for every Party —
//! Xmip's own server sides (`transport_ftp::serving`,
//! `transport_sftp::serving`), FTPS over Xmip's TLS with a certificate from
//! the estate's own self-signed source — each serving every receiving node
//! at once over one directory, and writes where each listens beside the
//! drop box, so every node finds them. Each server admits the Party alone,
//! by a password minted as it starts and checked by the password gate
//! (`crate::login`; open problem 59), written beside its address for the
//! nodes to present. The file protocol's directory is the Party's own under
//! the drop box, as it was.

use std::fmt;
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ed25519_dalek::SigningKey;
use provision::{Order, Provisioned, Purpose, Source};
use provision_self_signed::{SETTINGS, SelfSigned, TECHNOLOGY};
use transport::concurrent::Concurrent;
use transport::{Configured, Login, NodeStart, Transport};
use transport_file::FileTransport;
use transport_ftp::{FtpTransport, Store};
use transport_sftp::SftpTransport;
use transport_sftp::directory::Directory;
use xcore::settings::given;

use super::DropBox;
use crate::{Error, login};

/// Every protocol a Party drops over: the file family.
pub const PROTOCOLS: [&str; 4] = ["file", "ftp", "ftps", "sftp"];

/// The name the FTPS servers' certificate is for.
const SERVER_NAME: &str = "localhost";

/// How long a server waits on a client that stops mid-exchange, and a
/// client on a server.
const PATIENCE: Duration = Duration::from_secs(30);

/// The SFTP servers' host key, fixed: nothing checks it (no known hosts).
const HOST_SEED: [u8; 32] = [0x5e; 32];

/// A transport one side speaks to a Party's directory with.
pub(crate) type Speaking = Box<dyn Transport + Send + Sync>;

/// Whether `protocol` reaches its far end over a socket, each transfer a
/// connection of its own for FTP: its bursts are paced, and a node lists it
/// no oftener than its poll interval (`taker.rs`), so the machine's ports
/// are never spent.
#[must_use]
pub(crate) fn remote(protocol: &str) -> bool {
    protocol != "file"
}

/// Every how many rounds a Party drops a burst over `protocol`: every
/// round on a directory, every fifth over a server.
#[must_use]
pub(crate) fn bursts_every(protocol: &str) -> u64 {
    if remote(protocol) { 5 } else { 1 }
}

/// The far ends the roll stands up; [`FarEnds::stop`] ends them, and
/// dropped they are told to stop and not waited on.
pub struct FarEnds {
    serving: Vec<Concurrent>,
}

impl fmt::Debug for FarEnds {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FarEnds")
            .field("serving", &self.serving.len())
            .finish()
    }
}

impl FarEnds {
    /// An FTP, an FTPS and an SFTP server for each of `parties`, each where
    /// `drop_box` says it listens, and the FTPS anchor beside them.
    ///
    /// # Errors
    /// A certificate not made, a port not bound, an address not written,
    /// in words.
    pub fn start(drop_box: &DropBox, parties: &[&str]) -> Result<Self, Error> {
        let held = certificate()?;
        std::fs::create_dir_all(drop_box.servers()).map_err(Error::of)?;
        std::fs::write(
            drop_box.anchor(),
            held.anchors.as_deref().unwrap_or_default(),
        )
        .map_err(Error::of)?;
        let guard = Arc::new(
            tls::server_config(held.chain.as_bytes(), held.key.as_bytes()).map_err(Error::of)?,
        );
        let mut serving = Vec::new();
        for party in parties {
            for protocol in PROTOCOLS.into_iter().filter(|one| remote(one)) {
                let listener = TcpListener::bind("127.0.0.1:0").map_err(Error::of)?;
                // The Party's own login, its password checked by the
                // password gate (open problem 59); no key is enrolled, as
                // no Party logs in by one, so every key is refused.
                let secret = login::minted();
                let check = login::checking([(*party, secret.as_str())], Vec::new());
                let far = match protocol {
                    "sftp" => transport_sftp::serving(
                        listener,
                        SigningKey::from_bytes(&HOST_SEED),
                        Arc::new(Mutex::new(Directory::default())),
                        (Some(PATIENCE), check),
                    ),
                    _ => transport_ftp::serving(
                        listener,
                        Store::default(),
                        (Some(PATIENCE), check),
                        (protocol == "ftps").then(|| Arc::clone(&guard)),
                    ),
                }
                .map_err(|error| Error::failed(format!("{protocol} for {party}"), error))?;
                std::fs::write(drop_box.secret(protocol, party), secret).map_err(Error::of)?;
                std::fs::write(drop_box.address(protocol, party), far.address())
                    .map_err(Error::of)?;
                serving.push(far);
            }
        }
        Ok(Self { serving })
    }

    /// Stop every far end and wait for each to stop accepting, so their
    /// ports are free when this returns. Every one is stopped, whichever
    /// failed.
    ///
    /// # Errors
    /// The first far end whose accepting thread panicked, in words.
    pub fn stop(&mut self) -> Result<(), Error> {
        self.serving
            .drain(..)
            .map(|far| far.stop().map_err(Error::of))
            .fold(Ok(()), Result::and)
    }
}

/// The transport of `protocol` over the Party `party`'s directory, built on
/// `node` where a receiving node builds it; `None` while its far end has
/// not said where it listens.
///
/// # Errors
/// A transport that could not be built, in words.
pub(crate) fn transport(
    drop_box: &DropBox,
    protocol: &str,
    party: &str,
    node: Option<&NodeStart>,
) -> Option<Result<Speaking, Error>> {
    if protocol == "file" {
        let file = FileTransport::new(drop_box.location(party));
        return Some(on(file, node));
    }
    // The secret is written before the address, so a far end that says where
    // it listens has said what it admits.
    let address = std::fs::read_to_string(drop_box.address(protocol, party)).ok()?;
    let address = address.trim();
    let secret = match std::fs::read_to_string(drop_box.secret(protocol, party)) {
        Ok(secret) => secret,
        Err(error) => {
            return Some(Err(Error::failed(
                format!("{protocol} for {party}'s secret"),
                error,
            )));
        }
    };
    let ftp = || {
        FtpTransport::new(address)
            .logging_in(Login::new(party, secret.as_str()))
            .timing_out_after(PATIENCE)
    };
    Some(match protocol {
        "sftp" => on(
            SftpTransport::new(address)
                .logging_in_as(party)
                .with_password(secret.as_str())
                .timing_out_after(PATIENCE),
            node,
        ),
        "ftps" => trusted(drop_box.anchor().as_path())
            .and_then(|secured| on(ftp().secured(secured), node)),
        _ => on(ftp(), node),
    })
}

/// `built` on `node` where one is given, as the runtime builds a Receive
/// Location's transport.
fn on<T: Configured + Transport + Send + Sync + 'static>(
    built: T,
    node: Option<&NodeStart>,
) -> Result<Speaking, Error> {
    match node {
        Some(node) => built
            .on_node(node)
            .map(|built| Box::new(built) as Speaking)
            .map_err(Error::of),
        None => Ok(Box::new(built)),
    }
}

/// FTPS checked against the anchor at `anchor`, for the servers' name.
fn trusted(anchor: &Path) -> Result<tls::ClientSettings, Error> {
    let pem = std::fs::read(anchor).map_err(Error::of)?;
    let config = tls::trusting(&pem).map_err(Error::of)?;
    Ok(tls::ClientSettings::trusting(Arc::new(config)).named(SERVER_NAME))
}

/// A certificate for the servers' name from the estate's own self-signed
/// source: its chain, its key and the anchor a client trusts, as PEM.
fn certificate() -> Result<Provisioned, Error> {
    let given = [
        given("source", TECHNOLOGY),
        given("names", SERVER_NAME),
        given("lifetime", "24h"),
    ];
    let read = provision::read("node", &given, &[SETTINGS]).map_err(Error::of)?;
    let names = [SERVER_NAME.to_string()];
    let order = Order {
        purpose: Purpose::Node,
        names: &names,
        keep: Path::new("."),
    };
    SelfSigned::configured(&read.settings)
        .obtain(&order)
        .map_err(Error::of)
}
