//! Every crossing of the Reference Environment the proxy settings put
//! through a proxy, probed by the roll in a run's first round through the
//! proxy as it runs as a far end of its own (`proxying.rs`; ADR-0079: the
//! System Tests exercise every proxy the settings name): one judged
//! *reached through* opens its tunnel, one judged *blocked* is refused. The
//! crossings and their verdicts are `xmip-core-proxy`'s, the ones the
//! Permission, Firewall & Proxy Report presents; as local processes the far
//! ends listen on no network address of their own, so each proxy reaches every far end at the
//! [`Door`] the roll holds open, which the roll opens as it starts them
//! (`Externals::proxying`). On machines the proxies are machines of the
//! environment, and the Permission, Firewall & Proxy Report probes them.

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use proxy::Proxy;
use xproxy::{Probed, Verdict};

use super::running::Running;
use super::{ANSWER, Externals, proxying};
use crate::Error;
use crate::reference_environment::{proxies, source as selected_cluster};

/// How long a probe waits on a proxy of this computer: a bound on the
/// test, never on Xmip.
const PROBED_WITHIN: Duration = Duration::from_secs(5);

/// Where every far end is reached through a proxy as local processes: a
/// listener on loopback that takes each connection and closes it, the far
/// end's listener a tunnel opens to. Closed when dropped.
#[derive(Debug)]
pub struct Door {
    address: SocketAddr,
    closed: Arc<AtomicBool>,
    taking: Option<JoinHandle<()>>,
}

impl Door {
    /// A door opened on loopback.
    ///
    /// # Errors
    /// Where no port is free.
    pub fn open() -> Result<Self, Error> {
        let refused = |error: std::io::Error| Error::failed("REFUSED: the far ends' door", error);
        let listener = TcpListener::bind("127.0.0.1:0").map_err(refused)?;
        let address = listener.local_addr().map_err(refused)?;
        let closed = Arc::new(AtomicBool::new(false));
        let closing = Arc::clone(&closed);
        let taking = std::thread::spawn(move || {
            for taken in listener.incoming() {
                if closing.load(Ordering::Acquire) {
                    break;
                }
                drop(taken);
            }
        });
        Ok(Self {
            address,
            closed,
            taking: Some(taking),
        })
    }

    /// Where it listens.
    #[must_use]
    pub const fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for Door {
    /// Closed: its listener woken by one last connection and ended.
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        drop(TcpStream::connect_timeout(&self.address, PROBED_WITHIN));
        if let Some(taking) = self.taking.take() {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "a listener that panicked has closed all the same: a drop has no one \
                          to tell"
            )]
            let _ = taking.join();
        }
    }
}

/// One crossing probed through its proxy: who reaches whom, the proxy,
/// the verdict the settings give it, and what the probe met; whether that
/// is what the verdict says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub node: String,
    pub peer: String,
    pub proxy: String,
    pub verdict: &'static str,
    pub probed: Probed,
    pub as_said: bool,
}

impl Externals {
    /// Each forward proxy the proxy settings name among `named`, the
    /// Reference Environment's `[environment.far_ends] proxies`, started
    /// as `program` for the run of `cluster` beneath `area`, every far end
    /// reached at a door opened for them; where each listens read from what
    /// it says once ready.
    ///
    /// # Errors
    ///
    /// REFUSED, in words, where the settings do not read, the door does not
    /// open, or a proxy does not start or say where it listens.
    pub(super) fn proxying(
        &mut self,
        program: &Path,
        (cluster, area): (&str, &Path),
        named: &[String],
    ) -> Result<(), Error> {
        let stand_in = proxies()?;
        let forwards: Vec<&String> = named
            .iter()
            .filter(|name| stand_in.forward(name).is_some())
            .collect();
        if forwards.is_empty() {
            return Ok(());
        }
        let door = Door::open()?;
        let arguments = [
            "--proxy".to_string(),
            "--door".to_string(),
            door.address().to_string(),
        ];
        self.door = Some(door);
        for name in forwards {
            let running = Running::start(program, (cluster, name, area), &arguments, None)?;
            let said = running.said.recv_timeout(ANSWER).unwrap_or_default();
            let at = said
                .strip_prefix(proxying::LISTENING)
                .and_then(|address| address.trim().parse().ok())
                .ok_or_else(|| {
                    Error::refused(format!(
                        "REFUSED: the proxy {name} said '{said}' where it says where it listens"
                    ))
                })?;
            self.proxies.push((running, at));
        }
        Ok(())
    }

    /// Every crossing of the Reference Environment the proxy settings put
    /// through a proxy that runs as a far end of the run, probed through it:
    /// none where none runs.
    ///
    /// # Errors
    /// Where the settings, the firewall or the crossings do not read.
    pub fn proxied(&self) -> Result<Vec<Probe>, Error> {
        if self.proxies.is_empty() {
            return Ok(Vec::new());
        }
        let crossings = xfirewall::every_crossing(selected_cluster(), self.firewall.as_ref())
            .map_err(Error::told)?;
        let configured = xproxy::configured(selected_cluster()).map_err(Error::told)?;
        let stand_in = proxies()?;
        let judged = xproxy::judged(&crossings, Some(&stand_in), &configured);
        let mut found = Vec::new();
        for one in judged {
            let Some(through) = one.through.as_ref() else {
                continue;
            };
            let Some((_, at)) = self
                .proxies
                .iter()
                .find(|(running, _)| running.name == through.host())
            else {
                continue;
            };
            let here = Proxy::new(through.kind(), at.ip().to_string(), at.port());
            let crossing = &one.crossing;
            let target = (
                crossing.peer.as_str(),
                xproxy::port(crossing),
                crossing.protocol.as_str(),
            );
            let probed = xproxy::probe::probe(&here, target, None, Some(PROBED_WITHIN));
            let as_said = match (&one.verdict, &probed) {
                (Verdict::Blocked { .. }, Probed::Refused(_)) => true,
                (Verdict::Blocked { .. }, _) => false,
                (_, Probed::Opened(_)) => true,
                _ => false,
            };
            found.push(Probe {
                node: crossing.node.clone(),
                peer: crossing.peer.clone(),
                proxy: through.host().to_string(),
                verdict: one.verdict.words(),
                probed,
                as_said,
            });
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_door_takes_each_connection_and_closes_with_its_drop() {
        let door = Door::open().expect("a door should open");
        let address = door.address();
        assert!(TcpStream::connect_timeout(&address, PROBED_WITHIN).is_ok());
        // Its thread is joined as it is dropped: a drop that returns closed it.
        drop(door);
    }
}
