//! The image file a spawned process runs, named for the cluster and the
//! instance it is.
//!
//! The owner, 2026-09-20, reading `Get-Process Xmip-*` with two clusters up:
//! *these process names do not tell an operator or developer much. …
//! Cluster, Node and test suite shall be incorporated in the process name.*
//! Eleven rows said `xmip-system-test-node` six times over and nothing said
//! which cluster or which node.
//!
//! The shape is `xmip-system-test-<cluster>-roll`, `-cluster`,
//! `-node-<name>` and, for a far end outside the cluster,
//! `-external-<name>`: the kind is a marker the shape carries, so a node may be
//! called anything a file may be called — including `roll` (the owner,
//! 2026-09-20: *a node is a node and can have one or more roles, roll is
//! something different*).
//!
//! A process name is the **image file's** name, and a running process cannot
//! be renamed, so a name per instance is a file per instance. On every
//! system each is a hard link to the built binary, which costs a directory
//! entry, and a copy where a link cannot be made — another volume, a file
//! system without them (ADR-0053 clause 5). A link is the same file, so
//! where Windows lists an image it shows its executable's words and badge,
//! which name the purpose; its name and its declaration say which instance
//! it is (the owner, 2026-12-08: *Go with the hard link*; ADR-0053,
//! amendment 2026-12-08).
//!
//! The images are device-local and live where `XMIP_SYSTEM_TEST_IMAGES` says,
//! which `Start-XmipTest` sets under `.local-work/` (`CONTRIBUTING.md`:
//! `.local-work` is where). Told nothing, nothing is linked and the base
//! binary is run under its own name, which is what a roll started by hand and
//! this crate's own tests do.

use std::io;
use std::path::{Path, PathBuf};

use crate::environment::image_directory;

/// What the roll, the cluster and a node are called where no cluster names
/// them — the names ADR-0053 gave them, which stay the fallback.
const SUITE: &str = "xmip-system-test";

/// The word that marks a node, so that what a process is is carried by the
/// name's own shape rather than by words a node may not be called. The owner,
/// 2026-09-20: *a node is a node and can have one or more roles, roll is
/// something different.*
const NODE: &str = "node";

/// The process name one instance of the System Tests go by:
/// `xmip-system-test-<cluster>-<what>`, where `what` is `roll`, `cluster` or
/// `node-<name>`.
#[must_use]
pub fn named(cluster: &str, what: &str) -> String {
    format!("{SUITE}-{cluster}-{what}")
}

/// What the node called `name` of `cluster` goes by:
/// `xmip-system-test-<cluster>-node-<name>`. A node called `roll` reads as
/// `xmip-system-test-<cluster>-node-roll` and is nobody's roll, which is why no name
/// has to be forbidden.
#[must_use]
pub fn node_named(cluster: &str, name: &str) -> String {
    format!("{SUITE}-{cluster}-{NODE}-{name}")
}

/// Why a node cannot be called `name`, if it cannot: a node's name becomes a
/// file name, so it takes the shape a cluster's name takes and nothing more.
/// No word is reserved — the kind marker of `node_named` carries the
/// distinction. REFUSED at the door, never mangled quietly (ADR-0055).
#[must_use]
pub fn refusal(name: &str) -> Option<String> {
    if shaped(name) {
        return None;
    }
    Some(format!(
        "REFUSED: a node's name is letters, digits and hyphens starting with a \
         letter, because it is the last word of {SUITE}-<cluster>-{NODE}-<node> \
         and a file name: not {name}"
    ))
}

/// Whether `name` can end a process's name and a file's: letters, digits
/// and hyphens, starting with a letter. A node's name and a far end's
/// (`crate::external`) are both held to it.
#[must_use]
pub fn shaped(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_alphabetic())
        && name
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '-')
}

/// The image the instance called `what` of `cluster` runs: under the
/// directory `XMIP_SYSTEM_TEST_IMAGES` names, `base` laid down under the
/// instance's name ([`laid`]), and `base` itself where no directory was
/// named.
///
/// An image already there is used as it is, so a node the cluster restarts
/// runs the image it was started from rather than failing to replace a file
/// it still holds open.
///
/// # Errors
///
/// When the directory cannot be made, or the image cannot be laid down.
pub fn of(base: &Path, (cluster, what): (&str, &str)) -> io::Result<PathBuf> {
    image(base, &named(cluster, what))
}

/// The image the node called `name` of `cluster` runs, which is [`of`] with
/// the node marker in front of the name.
///
/// # Errors
///
/// As [`of`].
pub fn of_node(base: &Path, (cluster, name): (&str, &str)) -> io::Result<PathBuf> {
    image(base, &node_named(cluster, name))
}

/// The image the instance going by `name` runs, as [`of`] says.
fn image(base: &Path, name: &str) -> io::Result<PathBuf> {
    let Some(directory) = image_directory() else {
        return Ok(base.to_path_buf());
    };
    std::fs::create_dir_all(&directory)?;
    let image = directory.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if image.is_file() {
        return Ok(image);
    }
    laid(base, &image)?;
    Ok(image)
}

/// `image` laid down from `base`, on every system: a hard link, which costs
/// a directory entry and is the same file, so the image says what `base`
/// says wherever a system lists it; and a copy where a link cannot be made —
/// another volume, a file system without them (ADR-0053, amendment
/// 2026-12-08).
///
/// # Errors
///
/// The bytes could be neither linked nor copied.
fn laid(base: &Path, image: &Path) -> io::Result<()> {
    if std::fs::hard_link(base, image).is_err() {
        std::fs::copy(base, image)?;
    }
    Ok(())
}

/// What this process is called: the stem of the image it is running, which is
/// the name the operating system lists it under, else `fallback` where there
/// is no reading it. A process declares the name it actually goes by
/// (ADR-0053 clause 3), so the declaration cannot drift from the process list.
#[must_use]
pub fn this_process(fallback: &str) -> String {
    std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(Path::file_stem)
        .and_then(|stem| stem.to_str())
        .map_or_else(|| fallback.to_string(), ToString::to_string)
}

/// Take away every image this run made that is not still being run. A process
/// holds its own image open, so the one that clears the directory cannot
/// remove its own; `Stop-XmipTest` removes what is left, and the next roll on
/// the same cluster clears it before it starts.
#[expect(
    clippy::let_underscore_must_use,
    reason = "an image still being run, and so the directory holding it, cannot be \
              removed and is left for Stop-XmipTest or the next roll"
)]
pub fn clear() {
    let Some(directory) = image_directory() else {
        return;
    };
    if let Ok(entries) = std::fs::read_dir(&directory) {
        for entry in entries.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let _ = std::fs::remove_dir(&directory);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::test_cluster;
    use std::assert_matches;

    #[test]
    fn a_name_says_the_suite_the_cluster_and_which_of_the_tree_it_is() {
        let cluster = test_cluster();
        let (c, node) = (cluster.name.as_str(), cluster.node(0).name.as_str());
        assert_eq!(named(c, "roll"), format!("xmip-system-test-{c}-roll"));
        assert_eq!(named(c, "cluster"), format!("xmip-system-test-{c}-cluster"));
        assert_eq!(
            node_named(c, node),
            format!("xmip-system-test-{c}-node-{node}")
        );
        // Every one still answers the owner's one line, Get-Process xmip-*.
        for name in [named(c, "roll"), node_named(c, node)] {
            assert!(name.starts_with("xmip-"), "{name}");
        }
    }

    /// The owner, 2026-09-20: *a node is a node and can have one or more
    /// roles, roll is something different.* The marker keeps the two apart,
    /// so a node may be called anything a file may be called.
    #[test]
    fn a_node_called_roll_or_cluster_is_a_node_and_collides_with_nothing() {
        let cluster = test_cluster().name;
        let c = cluster.as_str();
        assert_eq!(refusal("roll"), None);
        assert_eq!(refusal("cluster"), None);
        assert_eq!(
            node_named(c, "roll"),
            format!("xmip-system-test-{c}-node-roll")
        );
        assert_ne!(node_named(c, "roll"), named(c, "roll"));
        assert_ne!(node_named(c, "cluster"), named(c, "cluster"));
    }

    #[test]
    fn a_node_named_what_no_file_can_be_called_is_refused_before_anything_spawns() {
        for node in &test_cluster().nodes {
            assert_eq!(refusal(&node.name), None);
        }
        assert_eq!(refusal("node-01"), None);
        for wrong in ["", "9lives", "a/b", "a b", "a.b", "a:b"] {
            let refusal = refusal(wrong).unwrap_or_else(|| panic!("{wrong}"));
            assert!(refusal.starts_with("REFUSED"), "{refusal}");
            assert!(refusal.contains("file name"), "{refusal}");
        }
    }

    /// Told no directory, nothing is linked: the base binary runs under its
    /// own name, which is what a hand-started roll and these tests do.
    #[test]
    fn no_image_directory_is_the_binary_itself() {
        let base = Path::new("target/debug/xmip-system-test-node");
        let cluster = test_cluster();
        let name = &cluster.node(0).name;
        assert_eq!(
            of_node(base, (&cluster.name, name))
                .expect("told no directory, the image should be the binary itself"),
            base.to_path_buf()
        );
    }

    /// An instance's image is a hard link to its binary where a link can be
    /// made, as it can beside the binary in one folder: under the instance's
    /// name, the file its volume numbers as the binary's, so it says what the
    /// binary says and costs a directory entry (ADR-0053, amendment
    /// 2026-12-08).
    #[test]
    fn an_image_is_a_link_to_its_binary_where_one_can_be_made() {
        let folder = crate::support::scratch("image");
        let base = folder.join(format!("{SUITE}-node{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&base, b"built").expect("the stand-in binary should be written");
        let image = folder.join(format!("{SUITE}-image{}", std::env::consts::EXE_SUFFIX));
        laid(&base, &image).expect("the image should be laid down");
        let file = runtime::directory_watch::identity(&base);
        assert_matches!(file, Some(_), "{}", base.display());
        assert_eq!(runtime::directory_watch::identity(&image), file);
    }

    /// A process declares the name it goes by, and the name it goes by is its
    /// image. Under cargo that image is the test binary, never the fallback.
    #[test]
    fn a_process_is_called_what_its_image_is_called() {
        let said = this_process("xmip-system-test-node");
        let running = std::env::current_exe().expect("a test should have an image");
        assert_eq!(
            said,
            running
                .file_stem()
                .and_then(|stem| stem.to_str())
                .expect("its stem should be readable")
        );
    }
}
