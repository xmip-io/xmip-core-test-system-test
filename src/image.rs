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
//! On Windows a process name is the **image file's** name, and a running
//! process cannot be renamed, so a name per instance is a file per instance.
//! What Windows shows beside the name — the description, the icon — is the
//! image's own resources, so there each instance's image is a copy stamped
//! with the words and the badge that say which instance it is: `Xmip test
//! node <node>, cluster <cluster>` (the owner, 2026-12-06: *The processes
//! that Xmip starts needs a name and a relevant description*; ADR-0053,
//! amendment 2026-12-06). Elsewhere nothing lists a process by its image's resources,
//! and the bytes are not copied where they need not be: a hard link costs
//! a directory entry, and a copy is the fallback where a link cannot be
//! made — another volume, a file system without them.
//!
//! The images are device-local and live where `XMIP_SYSTEM_TEST_IMAGES` says,
//! which `Start-XmipTest` sets under `.local-work/` (`CONTRIBUTING.md`:
//! `.local-work` is where). Told nothing, nothing is linked and the base
//! binary is run under its own name, which is what a roll started by hand and
//! this crate's own tests do.

use std::io;
use std::path::{Path, PathBuf};

use node::executable::Described;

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
    named(cluster, &marked(name))
}

/// A node's word in a process name.
fn marked(name: &str) -> String {
    format!("{NODE}-{name}")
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

/// The image the instance called `what` of `cluster` runs, saying `said`
/// where Windows lists it: under the directory `XMIP_SYSTEM_TEST_IMAGES`
/// names, a copy of `base` on Windows stamped with `said`'s words and icon
/// ([`laid`]), a hard link to it elsewhere, and `base` itself where no
/// directory was named.
///
/// An image already there is used as it is, so a node the cluster restarts
/// runs the image it was started from rather than failing to replace a file
/// it still holds open.
///
/// # Errors
///
/// When the directory cannot be made, or the image cannot be laid down.
pub fn of(base: &Path, (cluster, what): (&str, &str), said: &Described) -> io::Result<PathBuf> {
    let Some(directory) = image_directory() else {
        return Ok(base.to_path_buf());
    };
    std::fs::create_dir_all(&directory)?;
    let image = directory.join(format!(
        "{}{}",
        named(cluster, what),
        std::env::consts::EXE_SUFFIX
    ));
    if image.is_file() {
        return Ok(image);
    }
    laid(base, &image, said)?;
    Ok(image)
}

/// The image the node called `name` of `cluster` runs, which is [`of`] with
/// the node marker in front of the name.
///
/// # Errors
///
/// As [`of`].
pub fn of_node(
    base: &Path,
    (cluster, name): (&str, &str),
    said: &Described,
) -> io::Result<PathBuf> {
    of(base, (cluster, &marked(name)), said)
}

/// `image` laid down from `base` on Windows: copied, since what Windows lists
/// a process by is its image's own resources and a hard link shares them,
/// then stamped with `said`'s words and its purpose's icon, the version
/// `base` was built at ([`built_at`]), and `base`'s name as the file it was
/// (ADR-0053, amendment 2026-12-06). A copy of the node's binary costs its
/// bytes where a link cost a directory entry: measured in the amendment,
/// clause 10.
///
/// # Errors
///
/// The copy, or Windows refusing the stamp, as it said.
#[cfg(windows)]
fn laid(base: &Path, image: &Path, said: &Described) -> io::Result<()> {
    std::fs::copy(base, image)?;
    let original = base
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(SUITE);
    let resources = node::executable::resources(
        original,
        &said.description,
        &built_at(base),
        icon(said.icon),
    )
    .map_err(io::Error::other)?;
    runtime::ffi::stamped::stamp(image, &resources)
}

/// The version `base` says it was built at, as its own version resource
/// holds it — `xmip-service` is the root package's, not this crate's — and
/// this crate's where it holds none.
#[cfg(windows)]
fn built_at(base: &Path) -> String {
    runtime::ffi::stamped::version(base)
        .and_then(|block| codec::version::strings(&block).ok())
        .and_then(|said| said.into_iter().find(|(key, _)| key == "FileVersion"))
        .map_or_else(|| env!("CARGO_PKG_VERSION").to_string(), |(_, built)| built)
}

/// `image` laid down from `base` where an executable carries no description
/// to stamp: a hard link, which costs a directory entry, and a copy where a
/// link cannot be made — another volume, a file system without them.
///
/// # Errors
///
/// The bytes could be neither linked nor copied.
#[cfg(not(windows))]
fn laid(base: &Path, image: &Path, _said: &Described) -> io::Result<()> {
    if std::fs::hard_link(base, image).is_err() {
        std::fs::copy(base, image)?;
    }
    Ok(())
}

/// The icon of the purpose an image is stamped with, as `Sync-XmipEstate
/// -Brand` copies it to `src/icon`: the four the System Tests' images show.
#[cfg(windows)]
fn icon(purpose: &str) -> Option<&'static [u8]> {
    match purpose {
        "test-cluster" => Some(include_bytes!("icon/xmip-x-test-cluster.ico")),
        "test-node" => Some(include_bytes!("icon/xmip-x-test-node.ico")),
        "far-end-sender" => Some(include_bytes!("icon/xmip-x-far-end-sender.ico")),
        "far-end-receiver" => Some(include_bytes!("icon/xmip-x-far-end-receiver.ico")),
        _ => None,
    }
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
pub fn clear() {
    let Some(directory) = image_directory() else {
        return;
    };
    if let Ok(entries) = std::fs::read_dir(&directory) {
        for entry in entries.flatten() {
            std::fs::remove_file(entry.path()).ok();
        }
    }
    std::fs::remove_dir(&directory).ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::test_cluster;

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
        let said = node::executable::node(name, &cluster.name, node::Purpose::Test);
        assert_eq!(
            of_node(base, (&cluster.name, name), &said).expect("nothing to do"),
            base.to_path_buf()
        );
    }

    /// On Windows an instance's image is a copy that says which instance it
    /// is where Task Manager lists it: this test's own executable laid as a
    /// test node's image carries the node's words, Xmip as its product and
    /// maker, and its badge's icon (ADR-0053, amendment 2026-12-06).
    #[cfg(windows)]
    #[test]
    fn an_image_on_windows_says_which_instance_it_is() {
        let base = std::env::current_exe().expect("a test has an image");
        let folder = crate::support::scratch("image");
        let image = folder.join("xmip-system-test-image.exe");
        let cluster = test_cluster();
        let name = &cluster.node(0).name;
        let said = node::executable::node(name, &cluster.name, node::Purpose::Test);
        laid(&base, &image, &said).expect("laid");
        let block = runtime::ffi::stamped::version(&image).expect("a version resource");
        let strings = codec::version::strings(&block).expect("its strings");
        assert!(
            strings.contains(&("FileDescription".into(), said.description.clone())),
            "{strings:?}"
        );
        assert!(strings.contains(&("ProductName".into(), "Xmip".into())));
        assert!(strings.contains(&("CompanyName".into(), "Xmip".into())));
        assert_eq!(said.icon, "test-node");
    }

    /// A process declares the name it goes by, and the name it goes by is its
    /// image. Under cargo that image is the test binary, never the fallback.
    #[test]
    fn a_process_is_called_what_its_image_is_called() {
        let said = this_process("xmip-system-test-node");
        let running = std::env::current_exe().expect("a test has an image");
        assert_eq!(
            said,
            running
                .file_stem()
                .and_then(|stem| stem.to_str())
                .expect("a readable stem")
        );
    }
}
