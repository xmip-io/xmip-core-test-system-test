//! The Reference Environment, Xmip's one definition of an environment
//! (ADR-0028, amendments 2026-11-26 and 2026-11-28), as this repository
//! ships it: its text, its file, the firewall it names, and how a roll names
//! its cluster from it.

use configure::firewall::{self, Firewall};

/// The Reference Environment's file, from this repository's root: written
/// once, for [`CLUSTER`] and [`FILE`] alike.
macro_rules! reference {
    () => {
        "configuration/Xmip-reference-environment.xmip"
    };
}

/// The Reference Environment's text: its nodes, its Parties and its Xmip
/// Applications, the `RoundTrip` Application's section among them.
pub const CLUSTER: &str = include_str!(concat!("../", reference!()));

/// The Reference Environment's file, from the estate's root, where this
/// repository is mounted: the file a roll names as its cluster's.
pub const FILE: &str = concat!("test/core/system-test/", reference!());

/// The firewall's file the Reference Environment names in `[environment]
/// firewall`, beside it: the network's own the far ends stand behind, and so
/// no Xmip configuration (the owner, 2026-12-08: *Keep it in a TOML file*;
/// ADR-0028, amendment 2026-12-08).
pub const FIREWALL: &str = include_str!("../configuration/reference-environment-firewall.toml");

/// The Reference Environment's firewall: every opening of [`FIREWALL`],
/// each agreeing with the Node capabilities placement reads.
///
/// # Errors
/// Where the file does not read, or it and the Reference Environment
/// disagree (`Firewall::agrees`).
pub fn firewall() -> Result<Firewall, String> {
    let firewall = Firewall::read(FIREWALL)?;
    firewall.agrees(CLUSTER)?;
    Ok(firewall)
}

/// How a roll names its cluster for a person: the short name the Reference
/// Environment declares, `[service] short_name`, and its file. A file
/// declaring none names the file alone.
#[must_use]
pub fn naming() -> observe::Naming {
    observe::Naming {
        short_name: configure::service::short_name(CLUSTER)
            .ok()
            .flatten()
            .map_or_default(String::from),
        file: FILE.to_string(),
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
            .expect("the Reference Environment reads")
            .expect("the Reference Environment declares a short name");
        let naming = naming();
        assert_eq!(naming.short_name, declared.as_str());
        let xmip = std::path::Path::new(FILE)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("xmip"));
        assert!(xmip && FILE.starts_with("test/"), "{FILE}");
        assert_eq!(
            configure::cluster::cluster_name(CLUSTER).expect("reads"),
            Some(declared.to_string()),
            "the file names the cluster by its short name"
        );
        let fixture = configure::fixture::test_cluster();
        assert_eq!(fixture.name, declared.as_str());
        assert!(fixture.path.ends_with(FILE), "{}", fixture.path.display());
        assert_eq!(configure::fixture::REFERENCE_FILE, FILE);
    }
}
