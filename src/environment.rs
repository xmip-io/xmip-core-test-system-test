//! The roll's environment: every switch a roll reads, as the variable it
//! reads it from. The variables are external names and keep the prefix
//! (ADR-0030); `Xmip/New-XmipSystemTestEnvironment.ps1` sets them, and
//! `test/XmipTest.Test.ps1` holds that file against this one, so a switch the
//! roll reads is a switch an operator can reach.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::Error;
use crate::roster::Roster;
use crate::scenario;

/// What a run runs as, in the words of `Start-XmipTest`'s switches: as local
/// processes on one computer.
pub const PROCESS: &str = "Process";

/// What a run runs as on the virtual machines [`machines`] names.
pub const VIRTUAL_MACHINE: &str = "VirtualMachine";

/// What a run runs as in the containers [`machines`] names, each listener
/// the roll asks reached where its port is published on this computer.
pub const CONTAINER: &str = "Container";

/// The variable naming each node's and far end's virtual machine or
/// container.
const MACHINES: &str = "XMIP_SYSTEM_TEST_MACHINES";

/// The variable naming where this computer reaches each container's
/// listeners, published by the container tool.
const PUBLISHED: &str = "XMIP_SYSTEM_TEST_PUBLISHED";

/// The scenarios named in `XMIP_SYSTEM_TEST_SCENARIOS`: none named is every
/// one.
///
/// # Errors
///
/// When a name is no scenario, as [`scenario::chosen`] refuses it.
pub fn scenarios() -> Result<Vec<String>, Error> {
    let raw = std::env::var("XMIP_SYSTEM_TEST_SCENARIOS").ok();
    scenario::chosen(raw.as_deref())
}

/// The variable naming `cluster.xmip` a roll spawns the nodes of: the run's
/// own, written by `Start-XmipTest` from the Reference Environment, which
/// names the cluster, with the nodes `-Nodes`, `-NodeRole` and
/// `-NodeCapability` say, or its every node where `-Nodes` was not given
/// (ADR-0056, amendments 2026-10-03 and 2026-11-24; ADR-0028, amendment
/// 2026-11-28). The roll's alone: no test fixture reads a variable.
pub const CLUSTER_FILE: &str = "XMIP_SYSTEM_TEST_CLUSTER_FILE";

/// The roster a roll spawns: the nodes the cluster's file
/// [`CLUSTER_FILE`] names declares under `[nodes]`, each with the roles its
/// `roles` says and the Node capabilities its `capabilities` says, `online`
/// among them where it may assume the internet ([`Roster::of_cluster`];
/// ADR-0045; ADR-0056, amendment 2026-11-24). Nothing is read out of a
/// node's name, and nothing is counted or numbered: the nodes are
/// configuration.
///
/// # Errors
///
/// When no file is named or it cannot be read, or a word is no role or no
/// Node capability: REFUSED, naming the file (ADR-0055).
pub fn roster() -> Result<Roster, Error> {
    let (file, text) = cluster_file()?;
    Roster::of_cluster(&text).map_err(|problem| refused_file(&file, problem))
}

/// The run's cluster file [`CLUSTER_FILE`] names, and its text.
///
/// # Errors
///
/// When no file is named or it cannot be read: REFUSED, naming the file.
pub fn cluster_file() -> Result<(PathBuf, String), Error> {
    let file = std::env::var_os(CLUSTER_FILE)
        .filter(|named| !named.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            Error::refused(format!(
                "REFUSED: a roll spawns the nodes of a cluster's cluster.xmip; \
                 {CLUSTER_FILE} names none."
            ))
        })?;
    let text = std::fs::read_to_string(&file).map_err(|error| refused_file(&file, error))?;
    Ok((file, text))
}

/// The cluster file `file` REFUSED for `problem`, naming it.
fn refused_file(file: &Path, problem: impl Into<crate::error::Source>) -> Error {
    Error::failed(
        format!("REFUSED: the cluster file {}", file.display()),
        problem,
    )
}

/// The `xmip-service` a roll starts each node it does not simulate as,
/// `XMIP_SYSTEM_TEST_SERVICE`, which `Start-XmipTest` builds and sets: every
/// node of the run then a process of the assembled service, reaching Xmip
/// Storage over the wire as on machines of its own (ADR-0028, amendment
/// 2026-10-22). `None` where nothing named one, and every node not real is
/// simulated as before.
#[must_use]
pub fn service() -> Option<PathBuf> {
    std::env::var_os("XMIP_SYSTEM_TEST_SERVICE")
        .filter(|named| !named.is_empty())
        .map(PathBuf::from)
}

/// The virtual machines or containers the run runs on,
/// `XMIP_SYSTEM_TEST_MACHINES`, which `Start-XmipTest -VirtualMachine` sets,
/// for the System Tests and the Systems Tests alike, from what
/// `Deploy-XmipEnvironment` recorded on this host, and `-Container` from
/// the containers it made: each node's and far end's `name=address`, comma
/// separated. Every node of the run is then the machine at its address and
/// none is spawned in its place, and no name is resolved; `None` where it
/// is unset, and the run is local processes (ADR-0028, amendments
/// 2026-11-25). In containers `XMIP_SYSTEM_TEST_PUBLISHED` says where this
/// computer reaches each listener the roll asks ([`Machines::published`]).
///
/// # Errors
///
/// REFUSED, in words, where an entry is malformed ([`Machines::parse`],
/// [`Machines::published`]).
pub fn machines() -> Result<Option<Machines>, Error> {
    let given = |name: &str| {
        std::env::var(name)
            .ok()
            .filter(|said| !said.trim().is_empty())
    };
    let Some(said) = given(MACHINES) else {
        return Ok(None);
    };
    let machines = Machines::parse(&said)?;
    match given(PUBLISHED) {
        Some(published) => machines.published(&published).map(Some),
        None => Ok(Some(machines)),
    }
}

/// Each node's and far end's virtual machine or container, by name, as
/// `XMIP_SYSTEM_TEST_MACHINES` says it, and in containers where this
/// computer reaches each listener the roll asks, as
/// `XMIP_SYSTEM_TEST_PUBLISHED` says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Machines {
    at: Vec<(String, IpAddr)>,
    published: Vec<(String, u16, SocketAddr)>,
}

impl Machines {
    /// The machines `said` names: `name=address`, comma separated.
    ///
    /// # Errors
    ///
    /// REFUSED, naming the entry, where it is no `name=address`, its name is
    /// none a process can carry, its address is no IP address, or a name is
    /// said twice.
    pub fn parse(said: &str) -> Result<Self, Error> {
        let mut machines: Vec<(String, IpAddr)> = Vec::new();
        for entry in said.split(',').map(str::trim).filter(|one| !one.is_empty()) {
            let refused = |why: &str| {
                Error::refused(format!(
                    "REFUSED: {MACHINES} says {entry}, {why}; Start-XmipTest -VirtualMachine \
                     sets it from what Deploy-XmipEnvironment recorded, -Container from the \
                     containers it made"
                ))
            };
            let (name, address) = entry
                .split_once('=')
                .ok_or_else(|| refused("which is no name=address"))?;
            let name = name.trim();
            if !crate::image::shaped(name) {
                return Err(refused(
                    "and a name is letters, digits and hyphens starting with a letter",
                ));
            }
            #[expect(
                clippy::map_err_ignore,
                reason = "the entry and why it is refused are the operator's words; the \
                          parser's own would change what Start-XmipTest shows"
            )]
            let address: IpAddr = address
                .trim()
                .parse()
                .map_err(|_| refused("whose address is no IP address"))?;
            if machines.iter().any(|(known, _)| known == name) {
                return Err(refused("a name said twice"));
            }
            machines.push((name.to_string(), address));
        }
        Ok(Self {
            at: machines,
            published: Vec::new(),
        })
    }

    /// These machines, containers, with where this computer reaches each
    /// listener `said` names: `name:port=address:port`, comma separated, a
    /// container's port at the address the container tool published it on.
    ///
    /// # Errors
    ///
    /// REFUSED, naming the entry, where it is no `name:port=address:port`,
    /// its name is no machine's, or a listener is said twice.
    pub fn published(mut self, said: &str) -> Result<Self, Error> {
        for entry in said.split(',').map(str::trim).filter(|one| !one.is_empty()) {
            let refused = |why: &str| {
                Error::refused(format!(
                    "REFUSED: {PUBLISHED} says {entry}, {why}; Start-XmipTest -Container sets \
                     it from the ports it published"
                ))
            };
            let (listener, at) = entry
                .split_once('=')
                .ok_or_else(|| refused("which is no name:port=address:port"))?;
            let (name, port) = listener
                .trim()
                .split_once(':')
                .and_then(|(name, port)| Some((name, port.parse::<u16>().ok()?)))
                .ok_or_else(|| refused("whose listener is no name:port"))?;
            #[expect(
                clippy::map_err_ignore,
                reason = "the entry and why it is refused are the operator's words; the \
                          parser's own would change what Start-XmipTest shows"
            )]
            let at: SocketAddr = at
                .trim()
                .parse()
                .map_err(|_| refused("whose address is no address:port"))?;
            if self.address(name).is_none() {
                return Err(refused(&format!("and {MACHINES} names no {name}")));
            }
            if self
                .published
                .iter()
                .any(|(known, on, _)| known == name && *on == port)
            {
                return Err(refused("a listener said twice"));
            }
            self.published.push((name.to_string(), port, at));
        }
        Ok(self)
    }

    /// The address of the machine `name` runs on, where one is named: where
    /// the other machines reach it.
    #[must_use]
    pub fn address(&self, name: &str) -> Option<IpAddr> {
        self.at
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, address)| *address)
    }

    /// Where this computer reaches the listener on `port` of the machine
    /// `name`: where its port is published, in containers; at the machine's
    /// own address otherwise. `None` where no machine is named.
    #[must_use]
    pub fn reached(&self, name: &str, port: u16) -> Option<SocketAddr> {
        self.published
            .iter()
            .find(|(known, on, _)| known == name && *on == port)
            .map(|(_, _, at)| *at)
            .or_else(|| {
                self.address(name)
                    .map(|address| SocketAddr::new(address, port))
            })
    }

    /// What the run runs as on these machines: [`CONTAINER`] where their
    /// ports are published, [`VIRTUAL_MACHINE`] otherwise.
    #[must_use]
    pub fn runs_as(&self) -> &'static str {
        if self.published.is_empty() {
            VIRTUAL_MACHINE
        } else {
            CONTAINER
        }
    }
}

/// The folder of the operator certificate a roll asks a real node with,
/// `XMIP_SYSTEM_TEST_CERTIFICATE`, which `Start-XmipTest -VirtualMachine`
/// sets to the one `Deploy-XmipEnvironment` made, and `-Container` to the
/// one it made: `operator.pem`, the chain the cluster's authority signed,
/// `operator.key` and `anchors.pem`, that authority. `None` where nothing
/// named one.
#[must_use]
pub fn certificate() -> Option<PathBuf> {
    std::env::var_os("XMIP_SYSTEM_TEST_CERTIFICATE")
        .filter(|named| !named.is_empty())
        .map(PathBuf::from)
}

/// The directory a roll publishes in: `XMIP_SYSTEM_TEST_AREA`, where
/// `Start-XmipTest` keeps the run, else the temp directory.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    reason = "the area where Start-XmipTest named none, as before; recorded: rust-style.md 5f \
              allows the roll's own folder alone (the operation redo, 2026-12-09)"
)]
pub fn publish_area() -> PathBuf {
    std::env::var_os("XMIP_SYSTEM_TEST_AREA")
        .filter(|named| !named.is_empty())
        .map_or_else(std::env::temp_dir, PathBuf::from)
}

/// The System Tests' own certificate authority, `authority` in the area a
/// roll publishes in: the one `Get-XmipSystemTestLayout` names, which the
/// web host is served under and a tester's operator certificate is signed
/// by. The nodes a run starts are issued under it too, so it outlives the
/// run, and a phone or browser that trusts it keeps trusting the next run's
/// nodes (ADR-0028, amendment 2026-10-27). `Start-XmipTest` makes it, as
/// `Initialize-XmipSystemTestAuthority`, before the run starts any node.
#[must_use]
pub fn authority() -> PathBuf {
    publish_area().join("authority")
}

/// Where the roll of `cluster` publishes its snapshot, history and activity
/// in `area`: `<cluster>-snapshot.xmip`, `-history.toml` and
/// `-activity.toml`. The one place the names are decided; `Start-XmipTest`
/// asks `xmip-system-test-roll --publication <cluster> <area>` rather than
/// naming them again.
#[must_use]
pub fn publish_paths(cluster: &str, area: &Path) -> (PathBuf, PathBuf, PathBuf) {
    (
        area.join(format!("{cluster}-snapshot.xmip")),
        area.join(format!("{cluster}-history.toml")),
        area.join(format!("{cluster}-activity.toml")),
    )
}

/// Where the per-instance images of this run go, from
/// `XMIP_SYSTEM_TEST_IMAGES`: the device-local directory a cluster's roll, its
/// cluster process and its nodes are linked into, so each runs under a name
/// that says which cluster and which node it is (ADR-0053, amendment
/// 2026-09-20). `None` where nothing named one, and then nothing is linked and
/// every process keeps the binary's own name.
#[must_use]
pub fn image_directory() -> Option<PathBuf> {
    std::env::var_os("XMIP_SYSTEM_TEST_IMAGES")
        .filter(|named| !named.is_empty())
        .map(PathBuf::from)
}

/// The `HeavyPayload` payload size: `XMIP_SYSTEM_TEST_LOAD_BYTES` if set — a
/// plain number or a human size like `512mb` or `2gb` — else a megabyte. Note
/// the memory: peak is roughly twice this per pair, so a gigabyte wants a few
/// free.
#[must_use]
pub fn load_bytes() -> usize {
    let Some(raw) = std::env::var("XMIP_SYSTEM_TEST_LOAD_BYTES").ok() else {
        return 1024 * 1024;
    };
    let text = raw.trim().to_lowercase();
    let (number, unit) = text
        .find(|c: char| c.is_alphabetic())
        .map_or((text.as_str(), ""), |at| text.split_at(at));
    let scale: usize = match unit {
        "gb" | "g" => 1024 * 1024 * 1024,
        "mb" | "m" => 1024 * 1024,
        "kb" | "k" => 1024,
        _ => 1,
    };
    number
        .trim()
        .parse::<usize>()
        .map_or(1024 * 1024, |value| value.saturating_mul(scale))
}

/// The maximum wall-clock time to roll: `XMIP_SYSTEM_TEST_MAX_SECONDS` if set,
/// else no ceiling.
#[must_use]
pub fn max_seconds() -> Option<Duration> {
    std::env::var("XMIP_SYSTEM_TEST_MAX_SECONDS")
        .ok()
        .and_then(|raw| raw.trim().parse::<f64>().ok())
        .filter(|seconds| *seconds > 0.0)
        .map(Duration::from_secs_f64)
}

/// The factor on time: `XMIP_SYSTEM_TEST_TIME_FACTOR` if set, else `1.0` (real
/// time). Below one runs faster than real time, above one slower.
#[must_use]
pub fn time_factor() -> f64 {
    std::env::var("XMIP_SYSTEM_TEST_TIME_FACTOR")
        .ok()
        .and_then(|raw| raw.trim().parse::<f64>().ok())
        .unwrap_or(1.0)
}

/// Only the explicitly named roll may run the storage failover drill.
#[must_use]
pub fn storage_failover(cluster: &str) -> bool {
    std::env::var("XMIP_SYSTEM_TEST_STORAGE_FAILOVER").as_deref() == Ok(cluster)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::test_cluster;

    /// Each node's and far end's address, as `Start-XmipTest -VirtualMachine`
    /// writes them from the deployed record; one not named has none.
    #[test]
    fn the_machines_are_each_name_at_its_address() {
        let cluster = test_cluster();
        let (first, second) = (&cluster.node(0).name, &cluster.node(1).name);
        let said = format!("{first}=192.0.2.10, {second}=192.0.2.11,");
        let machines = Machines::parse(&said).expect("two machines");
        assert_eq!(machines.address(first), Some([192, 0, 2, 10].into()));
        assert_eq!(machines.address(second), Some([192, 0, 2, 11].into()));
        assert_eq!(
            machines.address("absent"),
            None,
            "a name not said has no machine"
        );
        assert_eq!(Machines::parse(" ").expect("none"), Machines::default());
    }

    /// An entry that is no `name=address`, a name no process can carry, an
    /// address that is none and a name said twice are each refused in words.
    #[test]
    fn a_malformed_entry_is_refused_naming_it() {
        let cluster = test_cluster();
        let name = &cluster.node(0).name;
        let cases = [
            (name.clone(), "no name=address"),
            (
                "two words=192.0.2.1".to_string(),
                "letters, digits and hyphens",
            ),
            (format!("{name}=machine.example"), "no IP address"),
            (
                format!("{name}=192.0.2.1,{name}=192.0.2.2"),
                "a name said twice",
            ),
        ];
        for (said, why) in cases {
            let refused = Machines::parse(&said).expect_err(&said).to_string();
            assert!(
                refused.starts_with(&format!("REFUSED: {MACHINES} says ")),
                "{refused}"
            );
            assert!(refused.contains(why), "{said}: {refused}");
            assert!(refused.contains("Deploy-XmipEnvironment"), "{refused}");
        }
    }

    /// In containers each listener the roll asks is reached where its port
    /// is published on this computer, and the container's own address is
    /// where the others reach it; a listener not published is at that
    /// address, and the run runs as containers.
    #[test]
    fn a_published_listener_is_reached_where_it_is_published() {
        let cluster = test_cluster();
        let (node, far) = (&cluster.node(0).name, &cluster.node(1).name);
        let machines = Machines::parse(&format!("{node}=192.0.2.20,{far}=192.0.2.21"))
            .expect("two containers");
        assert_eq!(machines.runs_as(), VIRTUAL_MACHINE, "nothing published");
        let said = format!("{node}:7401=127.0.0.1:50001, {far}:7423=127.0.0.1:50002");
        let published = machines.published(&said).expect("two listeners");
        let local = |port: u16| Some(SocketAddr::from(([127, 0, 0, 1], port)));
        assert_eq!(published.reached(node, 7401), local(50001));
        assert_eq!(published.reached(far, 7423), local(50002));
        assert_eq!(
            published.reached(node, 7443),
            Some(SocketAddr::from(([192, 0, 2, 20], 7443))),
            "a port not published is at the container's own address"
        );
        assert_eq!(published.address(node), Some([192, 0, 2, 20].into()));
        assert_eq!(published.runs_as(), CONTAINER);
        assert_eq!(published.reached("absent", 7401), None);
    }

    /// A published listener that is no `name:port=address:port`, names no
    /// machine, or is said twice is refused in words, naming the entry.
    #[test]
    fn a_malformed_published_listener_is_refused_naming_it() {
        let cluster = test_cluster();
        let name = &cluster.node(0).name;
        let machines = Machines::parse(&format!("{name}=192.0.2.20")).expect("one");
        let cases = [
            (format!("{name}:7401"), "no name:port=address:port"),
            (format!("{name}=127.0.0.1:1"), "no name:port"),
            (format!("{name}:7401=127.0.0.1"), "no address:port"),
            ("absent:7401=127.0.0.1:1".to_string(), "names no absent"),
            (
                format!("{name}:7401=127.0.0.1:1,{name}:7401=127.0.0.1:2"),
                "a listener said twice",
            ),
        ];
        for (said, why) in cases {
            let refused = machines
                .clone()
                .published(&said)
                .expect_err(&said)
                .to_string();
            assert!(
                refused.starts_with(&format!("REFUSED: {PUBLISHED} says ")),
                "{refused}"
            );
            assert!(refused.contains(why), "{said}: {refused}");
            assert!(refused.contains("Start-XmipTest -Container"), "{refused}");
        }
    }
}
