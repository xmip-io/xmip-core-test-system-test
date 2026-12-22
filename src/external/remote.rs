//! The far ends on virtual machines or in containers of their own, as the
//! roll reaches them: each the service `xmip-system-test-external --serve`
//! runs as on its machine (`serving.rs`), at the address the deployed
//! environment recorded for it, or where its control port is published in
//! containers (`environment::machines`), as a node is reached at its own,
//! its certificate checked for its name, and told over Xmip's mutual TLS
//! with the tester's operator certificate (`crate::real::operator`). No name
//! is resolved.
//!
//! The real nodes' Locations are bound as their environment bound them
//! (`configure::placed::far_ends::bound`, which `xmip-service --slice
//! --bind --listen` slices by): each Receive Location listens on its node,
//! at its machine's own address, where the far ends reach it, and each
//! round the sender whose turn it is pushes to it, so any sender
//! reaches any node that receives; each Send Port puts on the receiver of
//! its turn, a user of its own there whose password the roll mints and sets
//! on the node that takes it (`crate::far_end`). A receiver tells what it
//! took with its bytes, kept in a folder of the run's, where Carried judges
//! it.

use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use configure::placed::far_ends;
use configure::placed::{self, Placed};
use xfirewall::{Direction, Place};

use super::serving::{CONTROL_PORT, RECEIVER, SENDER, SERVE, User};
use super::{Externals, Named, Running, Told, named};
use crate::carried::{Arrived, Binding, Spot};
use crate::environment::{self, Machines};
use crate::error::Source;
use crate::real::RealNode;
use crate::reference_environment::source as selected_cluster;
use crate::{Error, login};

/// How long a far end may take to answer a connection.
const REACH: Duration = Duration::from_secs(5);

/// The virtual machines the far ends of the run of `cluster` run on, as
/// `environment::machines` names them, every far end the Reference
/// Environment names among them; `None` as local processes, where each far
/// end is a process of its own here.
///
/// # Errors
///
/// As `environment::machines`; REFUSED, naming them, where a far end has
/// no machine ([`every_far_end`]).
pub fn on_machines(cluster: &str) -> Result<Option<Machines>, Error> {
    let Some(machines) = environment::machines()? else {
        return Ok(None);
    };
    every_far_end(&named(selected_cluster())?, &machines, cluster)?;
    Ok(Some(machines))
}

/// Every far end of `named` has a machine in `machines`.
///
/// # Errors
///
/// REFUSED, naming in one sentence every far end with none, and the
/// `Deploy-XmipEnvironment` that makes them.
fn every_far_end(named: &Named, machines: &Machines, cluster: &str) -> Result<(), Error> {
    let missing: Vec<&str> = named
        .senders
        .iter()
        .chain(&named.receivers)
        .filter(|name| machines.address(name).is_none())
        .map(String::as_str)
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let (ends, have) = if missing.len() == 1 {
        ("end", "has")
    } else {
        ("ends", "have")
    };
    Err(Error::refused(format!(
        "REFUSED: the far {ends} {} {have} no virtual machine in the environment deployed \
         for cluster {cluster}: on virtual machines every far end is the machine \
         Deploy-XmipEnvironment made for it, and none is started here; \
         Deploy-XmipEnvironment -Path <the Reference Environment> makes them",
        missing.join(", ")
    )))
}

impl Externals {
    /// Every far end the Reference Environment names reached on its
    /// virtual machine in `machines` with the tester's `identity`, for the
    /// run of the real nodes `real` beneath `area`, each arrival told in
    /// `arrived`; with them every Receive
    /// Location and Send Port placed over `real`, a Receive Location at the
    /// address it listens at on its node, a Send Port where its receiver's
    /// takings are kept, which Carried judges.
    ///
    /// # Errors
    ///
    /// REFUSED, in words: a far end not reached or not ready, a node that
    /// did not take a password, or a placement the file refuses.
    pub fn connect(
        identity: &tls::Identity,
        (real, machines): (&[RealNode], &Machines),
        area: &Path,
        arrived: &Arrived,
    ) -> Result<(Self, Vec<Binding>), Error> {
        let named = named(selected_cluster())?;
        let reals: Vec<String> = real.iter().map(|node| node.name.clone()).collect();
        let present = placed::present(selected_cluster(), &reals).map_err(Error::told)?;
        let placements = placed::placements(selected_cluster(), &present).map_err(Error::told)?;
        let config = Arc::new(
            identity
                .client()
                .map_err(|error| Error::failed("REFUSED: the tester's certificate", error))?,
        );
        let firewall = crate::reference_environment::firewall()?;
        let mut started = Self {
            senders: Vec::new(),
            receivers: Vec::new(),
            delivered_to: Vec::new(),
            firewall: Some(firewall.clone()),
            tried_out: Vec::new(),
            turn: 0,
            // On machines the proxies are machines of the environment.
            proxies: Vec::new(),
            door: None,
        };
        for name in &named.senders {
            let at = (name.as_str(), machines);
            started
                .senders
                .push(reached(at, &config, &[SENDER.to_string()], None)?);
        }
        let mut users: Vec<Vec<String>> = vec![Vec::new(); named.receivers.len()];
        let mut bindings = Vec::new();
        let receivers = &named.receivers;
        for (placement, binding) in far_ends::bound(&placements, receivers, true, Some(&firewall)) {
            let node = real
                .iter()
                .find(|node| node.name == placement.node)
                .ok_or_else(|| {
                    Error::refused(format!(
                        "REFUSED: {} is no real node of the run",
                        placement.node
                    ))
                })?;
            let spot = match placement.placed {
                // Where the far ends reach the node: its machine's own
                // address, which in containers is not where this computer
                // reaches its operate listener.
                Placed::Receive => {
                    let host = machines.address(&node.name).ok_or_else(|| {
                        Error::refused(format!("REFUSED: {} has no machine", node.name))
                    })?;
                    Spot::Listening(binding.address.replace("0.0.0.0", &host.to_string()))
                }
                Placed::Send => {
                    let place = Place::Path(placement.folded());
                    let opened = firewall.far_end_at(&placement.node, Direction::Outbound, &place);
                    let at = named
                        .receivers
                        .iter()
                        .position(|one| Some(one.as_str()) == opened)
                        .ok_or_else(|| {
                            Error::refused(format!(
                                "REFUSED: no opening of the firewall lets {} on {} reach a receiver",
                                placement.name, placement.node
                            ))
                        })?;
                    let password = login::minted();
                    node.set_password(&placed::far_end_secret(&placement), &password)?;
                    let user = User {
                        account: placement.folded(),
                        password,
                        port: placement.name.clone(),
                    };
                    users[at].push(user.line());
                    let receiver = &named.receivers[at];
                    started
                        .delivered_to
                        .push((placement.name.clone(), receiver.clone()));
                    Spot::Folder(area.join("external").join(receiver))
                }
                Placed::Process => continue,
            };
            bindings.push(Binding { placement, spot });
        }
        for (name, mut told) in named.receivers.iter().zip(users) {
            let into = area.join("external").join(name);
            std::fs::create_dir_all(&into)
                .map_err(|error| Error::failed(format!("REFUSED: {}", into.display()), error))?;
            told.insert(0, RECEIVER.to_string());
            told.push(SERVE.to_string());
            let receiving = Told {
                arrived: Some(arrived),
                into: Some(into),
            };
            started.receivers.push(reached(
                (name.as_str(), machines),
                &config,
                &told,
                Some(receiving),
            )?);
        }
        Ok((started, bindings))
    }
}

/// The far end `name` reached on its machine in `machines`, at its control
/// port or where that port is published, its certificate checked for its
/// name, over Xmip's mutual TLS with `config`, told `said`, a line each, and
/// waited for until it is ready.
fn reached(
    (name, machines): (&str, &Machines),
    config: &Arc<tls::ClientConfig>,
    said: &[String],
    told: Option<Told<'_>>,
) -> Result<Running, Error> {
    let address = machines
        .reached(name, CONTROL_PORT)
        .ok_or_else(|| Error::refused(format!("REFUSED: the far end {name} has no machine")))?;
    told_at((name, name, address), config, said, told)
}

/// The far end `name` at `address`, its certificate naming it `host`,
/// reached over Xmip's mutual TLS with `config`, told `said`, a line each,
/// and waited for until it is ready.
fn told_at(
    (name, host, address): (&str, &str, SocketAddr),
    config: &Arc<tls::ClientConfig>,
    said: &[String],
    told: Option<Told<'_>>,
) -> Result<Running, Error> {
    let refused =
        |error: Source| Error::failed(format!("REFUSED: the far end {name} at {host}"), error);
    let tcp = TcpStream::connect_timeout(&address, REACH).map_err(|error| refused(error.into()))?;
    let guarded =
        tls::client_with(host, tcp, Arc::clone(config)).map_err(|error| refused(error.into()))?;
    let split = tls::duplex::split(guarded).map_err(|error| refused(error.into()))?;
    let mut writing = split.writing;
    for line in said {
        writeln!(writing, "{line}").map_err(|error| refused(error.into()))?;
    }
    writing.flush().map_err(|error| refused(error.into()))?;
    let told = told.unwrap_or(Told {
        arrived: None,
        into: None,
    });
    Running::ready((name, None), Some(Box::new(writing)), split.reading, told)
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::net::TcpListener;
    use std::time::Instant;

    use xcore::lock::Locked;

    use super::super::program::{Answer, Order};
    use super::super::serving;
    use super::*;
    use crate::carried::Carried;
    use crate::support::{scratch, test_cluster};

    /// On virtual machines every far end the cluster file names is at its
    /// machine's address; one with none is refused by its name, never
    /// resolved and never started here.
    #[test]
    fn a_far_end_with_no_virtual_machine_is_refused_by_name() {
        let named = named(selected_cluster()).expect("the cluster file's far ends");
        let cluster = test_cluster().name;
        let all: Vec<&String> = named.senders.iter().chain(&named.receivers).collect();
        let every: Vec<String> = all
            .iter()
            .enumerate()
            .map(|(at, name)| format!("{name}=192.0.2.{}", at + 1))
            .collect();
        let machines = Machines::parse(&every.join(",")).expect("every far end");
        assert!(every_far_end(&named, &machines, &cluster).is_ok());
        let without = Machines::parse(&every[1..].join(",")).expect("all but one");
        let refused = every_far_end(&named, &without, &cluster)
            .expect_err("one missing")
            .to_string();
        assert!(
            refused.starts_with(&format!("REFUSED: the far end {} has no virtual", all[0])),
            "{refused}"
        );
        assert!(
            refused.contains("Deploy-XmipEnvironment -Path"),
            "{refused}"
        );
    }

    /// A far end on a machine of its own, here on loopback, reached as the
    /// roll reaches one over Xmip's mutual TLS: a sender's session drops
    /// what it is handed, and a receiver's serves its Send Port over SFTP
    /// and tells what a Send Location put there with its bytes, kept where
    /// Carried judges it.
    #[test]
    fn a_far_end_on_a_machine_of_its_own_sends_and_receives_over_mutual_tls() {
        let base = scratch("external-machine");
        let now = observe::now_unix_nanos() / 1_000_000_000;
        let names = ["localhost".to_string(), "127.0.0.1".to_string()];
        for (who, folder) in [("EXTTX1", "far"), ("roll", "roll")] {
            provision::node::issue_into(
                &base.join("authority"),
                "the far ends' authority",
                who,
                &names,
                &base.join(folder),
                now,
            )
            .expect("issued");
        }
        let config = serving::identity(&base.join("far")).expect("the far end's certificate");
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let control = listener.local_addr().expect("its address");
        let sftp = TcpListener::bind("127.0.0.1:0")
            .and_then(|free| free.local_addr())
            .expect("a port")
            .to_string();
        let serving_at = sftp.clone();
        std::thread::spawn(move || serving::serve(&listener, &config, &serving_at, &|_| {}));
        let file = |leaf: &str| std::fs::read(base.join("roll").join(leaf)).expect("issued");
        let roll = Arc::new(
            tls::Identity::from_pem(&file("node.pem"), &file("node.key"), &file("anchors.pem"))
                .and_then(|identity| identity.client())
                .expect("the roll's certificate"),
        );
        let at = ("EXTTX1", "localhost", control);

        let dropping = base.join("drop");
        std::fs::create_dir_all(&dropping).expect("the Receive Location's folder");
        let mut sender = told_at(at, &roll, &[SENDER.to_string()], None).expect("ready");
        let order = Order {
            bytes: b"UNB+UNOC:3+A+B+261122:1900+X'".to_vec(),
            to: dropping.display().to_string(),
            name: "orders-0.edi".to_string(),
            node: test_cluster().with_role("receiving").name.clone(),
            path: "drop".to_string(),
        };
        let input = sender.input.as_mut().expect("its connection");
        writeln!(input, "{}", order.line().expect("a line")).expect("told");
        input.flush().expect("told");
        let answer = sender
            .said
            .recv_timeout(super::super::ANSWER)
            .expect("answered");
        assert_matches!(
            Answer::read(&answer),
            Some(Answer::Dropped(name, _)) if name == order.name,
            "{answer}"
        );
        assert_eq!(
            std::fs::read(dropping.join(&order.name)).expect("dropped"),
            order.bytes
        );

        let into = base.join("taken");
        std::fs::create_dir_all(&into).expect("the receiver's folder");
        let arrived = Carried::arrivals();
        let user = User {
            account: "sales-orders-to-erp".to_string(),
            password: "a password".to_string(),
            port: "Sales orders to ERP".to_string(),
        };
        let receiving = Told {
            arrived: Some(&arrived),
            into: Some(into.clone()),
        };
        let receiver = told_at(
            ("EXTRX1", "localhost", control),
            &roll,
            &[RECEIVER.to_string(), user.line(), SERVE.to_string()],
            Some(receiving),
        )
        .expect("ready");
        let mut client = transport_sftp::Client::connect(
            &sftp,
            &user.account,
            Some(transport_sftp::Credential::Password(user.password.clone())),
            (Some(REACH), &transport::Pinned::in_memory()),
        )
        .expect("a Send Location logs in");
        let claimant = transport::claim::Claimant::process();
        let order_bytes = transport::Outgoing::held(&order.bytes);
        client
            .place("", &claimant, "orders-0.edi", &order_bytes)
            .expect("put");
        let deadline = Instant::now() + REACH;
        while !arrived
            .locked()
            .keys()
            .any(|(file, _)| file == "orders-0.edi")
        {
            assert!(Instant::now() < deadline, "the receiver never told of it");
            std::thread::yield_now();
        }
        assert_eq!(
            std::fs::read(into.join("orders-0.edi")).expect("kept where it is judged"),
            order.bytes
        );
        // Each session ends with its connection.
        drop((sender, receiver));
    }
}
