//! The Reference Environment, Xmip's one definition of an environment
//! (ADR-0028, amendments 2026-11-26 and 2026-11-28), as this repository
//! ships it: its text, its file, the firewall and the proxy settings it
//! names, and how a roll names its cluster from it.

use std::sync::OnceLock;

use xfirewall::Firewall;
use xproxy::Proxies;

use crate::Error;

/// The Reference Environment's file, from this repository's root: written
/// once, for [`CLUSTER`] and [`FILE`] alike.
macro_rules! reference {
    () => {
        "configuration/Common Recommended Environment.xmip"
    };
}

/// The Reference Environment's text: its nodes, its Parties and its Xmip
/// Applications, the `RoundTrip` Application's section among them.
pub const CLUSTER: &str = include_str!(concat!("../", reference!()));

/// The Reference Environment's file, from the estate's root, where this
/// repository is mounted: the file a roll names as its cluster's.
pub const FILE: &str = concat!("test/core/system-test/", reference!());

// A roll owns one configuration for its lifetime. Each local far end inherits
// the same path. Standalone library tests have no roll and use the shipped Reference Environment.
struct Selected {
    file: String,
    text: String,
    parties: crate::parties::Parties,
    firewall: Firewall,
    proxies: Proxies,
}

static SELECTED: OnceLock<Selected> = OnceLock::new();

impl Selected {
    fn read(path: &std::path::Path, text: String) -> Result<Self, Error> {
        let companion = |key| -> Result<Option<String>, Error> {
            configure::cluster::environment_file(&text, key)
                .map_err(Error::told)?
                .map(|name| {
                    let file = path.with_file_name(name);
                    std::fs::read_to_string(&file)
                        .map_err(|why| Error::failed(file.display().to_string(), why))
                })
                .transpose()
        };
        let openings = companion("firewall")?
            .ok_or_else(|| Error::refused("The test environment needs a firewall file"))?;
        let firewall = Firewall::read(&openings).map_err(Error::told)?;
        firewall.agrees(&text).map_err(Error::told)?;
        let proxies = companion("proxy")?
            .map(|source| Proxies::read(&source))
            .transpose()
            .map_err(Error::told)?
            .unwrap_or_default();
        proxies.agrees(&text).map_err(Error::told)?;
        let parties = crate::parties::Parties::of(&text)?;
        Ok(Self {
            file: path.display().to_string(),
            text,
            firewall,
            proxies,
            parties,
        })
    }
}

/// Read the selected cluster before starting any workers.
///
/// # Errors
/// A missing or inconsistent file, or selecting twice in the same roll.
pub fn select() -> Result<(), Error> {
    let (path, text) = crate::environment::cluster_file()?;
    SELECTED
        .set(Selected::read(&path, text)?)
        .map_err(|_already_set| Error::refused("A roll already has a cluster"))
}

pub(crate) fn parties() -> Option<&'static crate::parties::Parties> {
    SELECTED.get().map(|selected| &selected.parties)
}

/// The source shared by placement, traffic and verification.
#[must_use]
pub fn source() -> &'static str {
    SELECTED.get().map_or(CLUSTER, |selected| &selected.text)
}

/// Replace the preview bindings with the addresses of this deployment.
pub(crate) fn bind(bound: &str) -> Result<String, Error> {
    configure::placed::with_bindings(source(), bound).map_err(Error::told)
}

/// The firewall's file the Reference Environment names in `[environment]
/// firewall`, beside it: the network's own the far ends stand behind, and so
/// no Xmip configuration (the owner, 2026-12-08: *Keep it in a TOML file*;
/// ADR-0028, amendment 2026-12-08).
pub const FIREWALL: &str = include_str!("../configuration/Common Recommended Environment.firewall");

/// The Reference Environment's firewall: every opening of [`FIREWALL`],
/// each agreeing with the Node capabilities placement reads.
///
/// # Errors
/// Where the file does not read, or it and the Reference Environment
/// disagree (`Firewall::agrees`), in the firewall's words.
pub fn firewall() -> Result<Firewall, Error> {
    if let Some(selected) = SELECTED.get() {
        return Ok(selected.firewall.clone());
    }
    let firewall = Firewall::read(FIREWALL).map_err(Error::told)?;
    firewall.agrees(CLUSTER).map_err(Error::told)?;
    Ok(firewall)
}

/// The proxy settings' file the Reference Environment names in
/// `[environment] proxy`, beside it: the infrastructure's own, standing in
/// for what IT sets on each machine, and so no Xmip configuration (the
/// owner, 2026-12-09: *Xmip may reach, but firewall and proxy settings make
/// the rules for reach of Xmip*; ADR-0079).
pub const PROXY: &str = include_str!("../configuration/Common Recommended Environment.proxy");

/// The Reference Environment's proxy settings: every node's of [`PROXY`],
/// its forward proxies and the reverse proxy in front of RX1, each node
/// they name one of the Reference Environment's.
///
/// # Errors
/// Where the file does not read, or names a node the Reference Environment
/// does not declare (`Proxies::agrees`), in the settings' words.
pub fn proxies() -> Result<Proxies, Error> {
    if let Some(selected) = SELECTED.get() {
        return Ok(selected.proxies.clone());
    }
    let proxies = Proxies::read(PROXY).map_err(Error::told)?;
    proxies.agrees(CLUSTER).map_err(Error::told)?;
    Ok(proxies)
}

/// How a roll names its cluster for a person: the short name the Reference
/// Environment declares, `[service] short_name`, and its file. A file
/// declaring none, or not read (a test holds that the shipped one reads),
/// names the file alone.
#[must_use]
pub fn naming() -> observe::Naming {
    observe::Naming {
        short_name: configure::service::short_name(source())
            .ok()
            .flatten()
            .map_or_default(String::from),
        file: SELECTED
            .get()
            .map_or(FILE, |selected| &selected.file)
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file names the cluster: declaring no `cluster_name`, the
    /// Reference Environment is named by its short name (the owner,
    /// 2026-11-28: *CT should not exist*; ADR-0028, amendment 2026-11-28),
    /// and it is the test cluster every language's fixture reads.
    #[test]
    fn a_roll_names_its_cluster_by_the_short_name_its_file_declares() {
        let declared = configure::service::short_name(CLUSTER)
            .expect("the Reference Environment should read")
            .expect("the Reference Environment should declare a short name");
        let naming = naming();
        assert_eq!(naming.short_name, declared.as_str());
        let xmip = std::path::Path::new(FILE)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("xmip"));
        assert!(xmip && FILE.starts_with("test/"), "{FILE}");
        assert_eq!(
            configure::cluster::cluster_name(CLUSTER).expect("the cluster's name should read"),
            Some(declared.to_string()),
            "the file names the cluster by its short name"
        );
        let fixture = configure::fixture::test_cluster();
        assert_eq!(fixture.name, declared.as_str());
        assert!(fixture.path.ends_with(FILE), "{}", fixture.path.display());
        assert_eq!(configure::fixture::REFERENCE_FILE, FILE);
    }

    /// The file it names in `[environment] proxy` is the one shipped beside
    /// it, and every node and proxy it names is the Reference Environment's.
    #[test]
    fn the_proxy_settings_it_names_beside_it_read_and_agree() {
        assert_eq!(
            configure::cluster::environment_file(CLUSTER, xproxy::PROXY),
            Ok(Some("Common Recommended Environment.proxy".to_string()))
        );
        let proxies = proxies().expect("the proxy settings should read and agree");
        let cluster = configure::fixture::test_cluster();
        let alone = |role: &str| {
            cluster
                .nodes
                .iter()
                .filter(|node| node.roles == [role])
                .map(|node| node.name.as_str())
                .collect::<Vec<_>>()
        };
        let (sending, receiving) = (alone("sending"), alone("receiving"));
        // The third node that sends alone goes through PRX1, and RPX1 stands
        // in front of the first that receives alone.
        assert!(proxies.settings(sending[2]).is_some(), "{sending:?}");
        assert!(proxies.in_front_of(receiving[0]).is_some(), "{receiving:?}");
        let far_ends = crate::external::named(CLUSTER).expect("the far ends should be named");
        assert_eq!(far_ends.proxies, ["PRX1", "PRX2", "RPX1"]);
    }
}
