//! The far ends outside the cluster: the senders that drop the Parties'
//! documents into the Receive Locations and the receivers that take what the
//! Send Ports deliver, each a process of its own (the owner's node plan,
//! 2026-11-22: *the [System Tests'] far ends, processes of their own*; ADR-0028
//! clause 2 and amendment 2026-11-22). They are named in the Reference
//! Environment, `[environment.far_ends]`, never in code, and each runs the
//! program `xmip-system-test-external`: as local processes from an image of
//! its own, `xmip-system-test-<cluster>-external-<name>` (ADR-0053), told
//! through its input; on a virtual machine of its own as the service it
//! serves as there ([`serving`]), told over Xmip's mutual TLS ([`remote`]).
//!
//! **Who reaches what.** The Reference Environment's firewall says it
//! (`xmip-core-firewall`; ADR-0028, amendment 2026-12-08): each Receive
//! Location's document goes through the sender its opening names, and each
//! Send Port delivers to the receiver its opening names, the rule the nodes
//! on machines are bound by too (`configure::placed::far_ends::bound`). As
//! local processes each far end is started behind the firewall
//! ([`firewall`]), and in the first round the roll tries every pair the
//! firewall refuses, each far end refusing and auditing it ([`crossing`]).
//! A run whose nodes are not the ones the firewall opens for — `-Nodes`
//! naming its own — has none between: each Location's document goes through
//! the next sender in turn, and each Send Port delivers to the receiver of
//! its turn (`configure::placed::far_ends::far_end_of`), as before
//! 2026-12-08.
//!
//! **What the roll does with them** ([`Externals`]): it hands a sender each
//! file to drop and waits until the sender says it did; each receiver tells
//! it what arrived at which Send Port and when, the file moved into the
//! receiver's own folder, where Carried judges it as before
//! (`crate::carried`). Each ends when its input does, as the run ends or
//! the roll with it, and audits what it carried ([`program`]).
//!
//! **The proxies.** The forward proxies the Reference Environment's proxy
//! settings name run as far ends of their own too ([`proxying`];
//! ADR-0079), each reaching every far end at the door the roll holds open,
//! and in the first round the roll probes through them every crossing the
//! settings put through a proxy ([`proxied`]).

pub mod command;
pub mod crossing;
pub mod firewall;
mod naming;
pub mod program;
pub mod proxied;
pub mod proxying;
pub mod remote;
mod running;
pub mod serving;

use std::io::Write;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use configure::placed::far_ends::far_end_of;
use configure::placed::{Placed, Placement};
use xfirewall::{Direction, Firewall, Place};

use crate::Error;
use crate::carried::{Arrived, Binding, Spot};
use crate::reference_environment::CLUSTER;
pub use naming::{Named, named};
use program::{Answer, Order};
use proxied::Door;
use running::{Running, Told};

/// How long a sender may take to say it dropped a file: a bound on the
/// test, never on Xmip. A far end's readiness has no bound of time: it is
/// waited for until it says so or ends (`running.rs`).
const ANSWER: Duration = Duration::from_secs(5);

/// How long a far end may take to end once its input does.
const STOPPING: Duration = Duration::from_secs(5);

/// The far ends of a run, started.
#[derive(Debug)]
pub struct Externals {
    senders: Vec<Running>,
    receivers: Vec<Running>,
    /// Each Send Port, by name, and the receiver it delivers to.
    delivered_to: Vec<(String, String)>,
    /// The firewall between them and the nodes; none where the run's nodes
    /// are not the ones it opens for.
    firewall: Option<Firewall>,
    /// Each pair the firewall refuses outbound that a receiver was given
    /// to try: the node, the receiver and the Send Port.
    tried_out: Vec<(String, String, String)>,
    /// With no firewall, the sender whose turn is next.
    turn: usize,
    /// Each forward proxy the proxy settings name, running, and where it
    /// listens; none where the run's nodes are not the Reference
    /// Environment's.
    proxies: Vec<(Running, SocketAddr)>,
    /// Where the proxies reach every far end; closed after them.
    door: Option<Door>,
}

/// Whether `placement` crosses an opening of `firewall`: a Receive Location
/// from a sender, a Send Port to a receiver. A Work Process crosses none.
fn crosses(firewall: &Firewall, placement: &Placement) -> bool {
    let place = Place::Path(placement.folded());
    match placement.placed {
        Placed::Receive => firewall
            .far_end_at(&placement.node, Direction::Inbound, &place)
            .is_some(),
        Placed::Send => firewall
            .far_end_at(&placement.node, Direction::Outbound, &place)
            .is_some(),
        Placed::Process => true,
    }
}

impl Externals {
    /// The far ends the Reference Environment names, each started as
    /// `program` for the run of `cluster` over `bindings` behind its
    /// firewall: every sender, and every receiver watching the folders of
    /// the Send Ports its openings name, taking into a folder of its own
    /// beneath `area` and telling `arrived`, and given one Send Port of each
    /// sending node the firewall refuses it, to try. With them, each Send
    /// Port's binding as Carried judges it: at its receiver's folder.
    ///
    /// # Errors
    ///
    /// REFUSED, in words, where the file or its firewall does not read, a
    /// folder cannot be made, or a far end does not start; those already
    /// started are ended.
    pub fn start(
        program: &Path,
        (cluster, area): (&str, &Path),
        bindings: &[Binding],
        arrived: &Arrived,
    ) -> Result<(Self, Vec<Binding>), Error> {
        let named = named(CLUSTER)?;
        let firewall = crate::reference_environment::firewall()?;
        let behind = bindings
            .iter()
            .all(|one| crosses(&firewall, &one.placement));
        let mut started = Self {
            senders: Vec::new(),
            receivers: Vec::new(),
            delivered_to: Vec::new(),
            firewall: behind.then_some(firewall),
            tried_out: Vec::new(),
            turn: 0,
            proxies: Vec::new(),
            door: None,
        };
        let guarded = || behind.then(|| "--firewall".to_string());
        for name in &named.senders {
            let sending: Vec<String> = ["--sender".to_string()]
                .into_iter()
                .chain(guarded())
                .collect();
            let running = Running::start(program, (cluster, name, area), &sending, None)?;
            started.senders.push(running);
        }
        let ports: Vec<&Binding> = bindings
            .iter()
            .filter(|one| one.placement.placed == Placed::Send)
            .collect();
        let mut judged = Vec::new();
        for (turn, name) in named.receivers.iter().enumerate() {
            let into = area.join("external").join(name);
            std::fs::create_dir_all(&into)
                .map_err(|error| Error::failed(format!("REFUSED: {}", into.display()), error))?;
            let mut arguments = vec![
                "--receiver".to_string(),
                "--into".to_string(),
                into.display().to_string(),
            ];
            arguments.extend(guarded());
            for (at, port) in ports.iter().enumerate() {
                let Spot::Folder(folder) = &port.spot else {
                    continue;
                };
                let placement = &port.placement;
                let place = Place::Path(placement.folded());
                let opened = started.firewall.as_ref().map_or_else(
                    || far_end_of(at, named.receivers.len()) == turn,
                    |firewall| {
                        firewall.far_end_at(&placement.node, Direction::Outbound, &place)
                            == Some(name.as_str())
                    },
                );
                let tried = !opened && started.tries_out(placement, name);
                if !opened && !tried {
                    continue;
                }
                arguments.extend([
                    "--port".to_string(),
                    placement.name.clone(),
                    folder.display().to_string(),
                    placement.node.clone(),
                    placement.folded(),
                ]);
                if tried {
                    let pair = (placement.node.clone(), name.clone(), placement.name.clone());
                    started.tried_out.push(pair);
                    continue;
                }
                started
                    .delivered_to
                    .push((placement.name.clone(), name.clone()));
                judged.push(Binding {
                    placement: placement.clone(),
                    spot: Spot::Folder(into.clone()),
                });
            }
            let running =
                Running::start(program, (cluster, name, area), &arguments, Some(arrived))?;
            started.receivers.push(running);
        }
        if behind {
            started.proxying(program, (cluster, area), &named.proxies)?;
        }
        Ok((started, judged))
    }

    /// `bytes` dropped as `name` where the Receive Location `placement`
    /// takes them, `to` — its folder, or the address it listens at on its
    /// node — by the sender its opening names, or with no firewall the
    /// sender whose turn is next, waited for until it says so: that
    /// sender's name, and the instant it dropped them.
    ///
    /// # Errors
    ///
    /// What went wrong, in words: no opening names a sender for it, or the
    /// sender said it failed, said nothing in time, or has ended.
    pub fn dropped(
        &mut self,
        placement: &Placement,
        bytes: &[u8],
        (to, name): (&str, &str),
    ) -> Result<(&str, Instant), Error> {
        let turn = if let Some(firewall) = &self.firewall {
            let place = Place::Path(placement.folded());
            let opened = firewall.far_end_at(&placement.node, Direction::Inbound, &place);
            opened
                .and_then(|named| self.senders.iter().position(|one| one.name == named))
                .ok_or_else(|| {
                    Error::refused(format!(
                        "no opening of the firewall lets a sender reach {} on {}",
                        placement.name, placement.node
                    ))
                })?
        } else {
            let turn = far_end_of(self.turn, self.senders.len());
            self.turn += 1;
            turn
        };
        let order = Order {
            bytes: bytes.to_vec(),
            to: to.to_string(),
            name: name.to_string(),
            node: placement.node.clone(),
            path: placement.folded(),
        };
        let answer = self.answered(turn, &order)?;
        let sender = &self.senders[turn];
        match answer {
            Answer::Dropped(_, at) => {
                sender.carried.fetch_add(1, Ordering::Relaxed);
                Ok((&sender.name, program::instant_of(at)))
            }
            Answer::Failed(_, problem) => Err(Error::refused(format!(
                "{} could not drop it: {problem}",
                sender.name
            ))),
        }
    }

    /// `order` handed to the sender at `turn`, and its answer waited for.
    ///
    /// # Errors
    ///
    /// The sender said nothing of it in time, or has ended, in words.
    fn answered(&mut self, turn: usize, order: &Order) -> Result<Answer, Error> {
        let sender = self
            .senders
            .get_mut(turn)
            .ok_or_else(|| Error::refused("no sender is running"))?;
        let line = order.line()?;
        let input = sender
            .input
            .as_mut()
            .ok_or_else(|| Error::refused(format!("{} has ended", sender.name)))?;
        writeln!(input, "{line}")
            .and_then(|()| input.flush())
            .map_err(|error| {
                Error::failed(
                    format!("{} was not told of {}", sender.name, order.name),
                    error,
                )
            })?;
        let deadline = Instant::now() + ANSWER;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let said = sender
                .said
                .recv_timeout(left)
                .map_err(|error| match error {
                    RecvTimeoutError::Timeout => Error::refused(format!(
                        "{} said nothing of {} within {ANSWER:?}",
                        sender.name, order.name
                    )),
                    RecvTimeoutError::Disconnected => {
                        Error::refused(format!("{} has ended", sender.name))
                    }
                })?;
            let Some(answer) = Answer::read(&said) else {
                continue;
            };
            let (Answer::Dropped(of, _) | Answer::Failed(of, _)) = &answer;
            if *of == order.name {
                return Ok(answer);
            }
        }
    }

    /// The receiver the Send Port `port` delivers to.
    #[must_use]
    pub fn receiver_of(&self, port: &str) -> Option<&str> {
        self.delivered_to
            .iter()
            .find(|(of, _)| of == port)
            .map(|(_, receiver)| receiver.as_str())
    }

    /// What each far end carried so far, in words: `<sender> sent <n>`,
    /// then `<receiver> received <n>`.
    #[must_use]
    pub fn words(&self) -> String {
        let said = |group: &[Running], verb: &str| {
            group
                .iter()
                .map(|one| {
                    let carried = one.carried.load(Ordering::Relaxed);
                    format!("{} {verb} {carried}", one.name)
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!(
            "{}; {}",
            said(&self.senders, "sent"),
            said(&self.receivers, "received")
        )
    }
}

impl Externals {
    /// Every far end ended by the end of its input, waited for, and killed
    /// where it did not end; one on a machine of its own ends its session
    /// with the connection. The door the proxies reach the far ends at is
    /// closed after them.
    ///
    /// # Errors
    ///
    /// Each far end that did not end and could not be killed or waited for,
    /// in words; every other is ended all the same.
    pub fn end(mut self) -> Result<(), Error> {
        self.told_to_end();
        let mut unended = Vec::new();
        for one in self.every() {
            let Some(child) = one.child.as_mut() else {
                continue;
            };
            if crate::served::exited(child, STOPPING) {
                continue;
            }
            #[expect(
                clippy::let_underscore_must_use,
                reason = "one that cannot be killed has ended already: the wait says whether it has"
            )]
            let _ = child.kill();
            if let Err(error) = child.wait() {
                unended.push(format!("{}: {error}", one.name));
            }
        }
        if unended.is_empty() {
            return Ok(());
        }
        Err(Error::refused(format!(
            "far ends not ended: {}",
            unended.join("; ")
        )))
    }

    /// Every far end's input ended, which ends it: the signal alone, never
    /// waited for.
    fn told_to_end(&mut self) {
        for one in self.every() {
            drop(one.input.take());
        }
    }

    /// Every far end: the senders, the receivers, then the proxies.
    fn every(&mut self) -> impl Iterator<Item = &mut Running> {
        let proxies = self.proxies.iter_mut().map(|(running, _)| running);
        self.senders
            .iter_mut()
            .chain(self.receivers.iter_mut())
            .chain(proxies)
    }
}

impl Drop for Externals {
    /// Every far end told to end by the end of its input, never waited for:
    /// [`Externals::end`] waits. The door the proxies reach the far ends at
    /// is closed after them, as the last of what it holds.
    fn drop(&mut self) {
        self.told_to_end();
    }
}

#[cfg(test)]
mod tests;
