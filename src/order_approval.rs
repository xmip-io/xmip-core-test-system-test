//! The System Tests' Work Process, *Order approval*: its design
//! (`configuration/order-approval.bpmn`), the unit its nodes load (the
//! example `order_approval`, what `process::generate` makes of the design,
//! held to it by a test here), and what the design assigns, which the rig
//! follows a document through once the Work Process has published it
//! (`crate::documents`; ADR-0066 clause 4).

use std::fmt;

use assign::Assignment;
use process::generate::{Generated, Origin};
use process::{DesignFormat, Program, Step};

use crate::Error;

/// The design, as the developer drew it.
pub const DESIGN: &str = include_str!("../configuration/order-approval.bpmn");

/// Where the unit is and what it is called: the `[[modules]]` entry of the
/// Reference Environment names this module, and its library is the example
/// `order_approval`.
pub const ORIGIN: Origin<'static> = Origin {
    design: "order-approval.bpmn",
    format: process_bpmn::FORMAT,
    module: "order-approval",
    version: (0, 1, 0),
};

/// The design compiled, as a node's unit holds it.
///
/// # Errors
///
/// The compiler's refusal, in its words.
pub fn program() -> Result<Program, Error> {
    process_bpmn::Bpmn
        .compile(DESIGN, &process::NoResources)
        .map_err(|refused| {
            let said = fmt::from_fn(|out| {
                for (at, one) in refused.iter().enumerate() {
                    if at > 0 {
                        out.write_str("; ")?;
                    }
                    write!(out, "{one}")?;
                }
                Ok(())
            });
            Error::failed(ORIGIN.design, said.to_string())
        })
}

/// The unit the design compiles into now: its library's source and its
/// `[[modules]]` entry.
///
/// # Errors
///
/// As [`program`], or the generator's refusal of the module's name.
pub fn generated() -> Result<Generated, Error> {
    process::generate::unit(&program()?, &ORIGIN).map_err(Error::told)
}

/// The unit's library file, as this system names it.
#[must_use]
pub fn library_file() -> String {
    process::generate::library_file(ORIGIN.module)
}

/// Every assignment the design makes before it publishes, in its flow's
/// order from its start: what a Message it publishes carries beside what it
/// arrived with. The design is one flow with no branch, so its first
/// publish is the one it makes; a design with branches would be followed by
/// its engine, not walked.
///
/// # Errors
///
/// As [`program`], or where the flow loops before it publishes.
pub fn assignments() -> Result<Vec<Assignment>, Error> {
    let program = program()?;
    let mut made = Vec::new();
    let mut at = program.starts.first().copied();
    let mut steps = 0;
    while let Some(place) = at {
        steps += 1;
        if steps > program.nodes.len() {
            return Err(Error::failed(
                ORIGIN.design,
                "its flow loops before it publishes",
            ));
        }
        at = match program.node(place).map(|node| &node.step) {
            Some(Step::Start { next } | Step::Wait { next }) => Some(*next),
            Some(Step::Call { work, next }) => {
                if let process::program::Work::Assign(assigned) = work {
                    made.extend(assigned.iter().cloned());
                }
                Some(*next)
            }
            _ => None,
        };
    }
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `source` with its layout taken out, as the runtime's example unit is
    /// compared: every blank, and a comma before a closing bracket.
    fn unlaid(source: &str) -> String {
        source
            .split_whitespace()
            .collect::<String>()
            .replace(",]", "]")
            .replace(",)", ")")
    }

    /// The unit the nodes load is what its design generates now, laid out
    /// as `cargo fmt` lays it, so it cannot drift from the design or from
    /// `process::generate`.
    #[test]
    fn the_unit_the_nodes_load_is_what_its_design_generates_now() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/order_approval.rs");
        let held = std::fs::read_to_string(&path).expect("the example unit should be read");
        let now = generated().expect("the design should compile").library;
        assert!(
            unlaid(&held) == unlaid(&now),
            "{} is not what its design generates now; generated:\n{now}",
            path.display()
        );
    }

    /// Waiting for one approval to close must leave other Streams free to start.
    #[test]
    fn sales_orders_are_sequenced_by_origin_during_timed_approval() {
        let folder = crate::documents::shipped_folder().with_file_name("configuration");
        for file in std::fs::read_dir(folder).expect("configurations") {
            let path = file.expect("entry").path();
            if path.extension().is_some_and(|ext| ext == "xmip") {
                independent(&std::fs::read_to_string(path).expect("configuration"));
            }
        }
    }

    fn independent(source: &str) {
        let documents =
            crate::documents::Documents::read(&crate::documents::shipped_folder(), source)
                .expect("documents");
        let applications = configure::applications(source).expect("the cluster reads");
        let cluster: toml::Table = source.parse().expect("the cluster is TOML");
        let sets = cluster["correlations"]
            .as_array()
            .expect("Correlation sets");
        let mut orders = applications
            .iter()
            .flat_map(|app| &app.receive_locations)
            .filter(|location| {
                let folder = configure::placed::far_ends::folded(&location.name);
                documents
                    .of(&location.name, &folder)
                    .expect("traffic")
                    .iter()
                    .any(|file| documents.processed(&file.bytes).get("Approval").is_some())
            })
            .peekable();
        assert!(orders.peek().is_some());
        for location in orders {
            let name = location.correlation.as_deref().expect("sales order set");
            let set = sets
                .iter()
                .find(|set| set["name"].as_str() == Some(name))
                .expect("the named set exists");
            let keys = set["keys"].as_array().expect("the set has keys");
            assert_eq!(keys.len(), 1);
            assert_eq!(keys[0].as_str(), Some("journey:origin"));
        }
    }

    /// The design marks an order approved before it publishes it, and the
    /// cluster's file declares the module its unit is, under the name the
    /// generator gives it.
    #[test]
    fn an_order_is_marked_approved_and_the_cluster_declares_its_unit() {
        let made = assignments().expect("the design's assignments should be read");
        assert_eq!(made.len(), 1, "{made:?}");
        assert_eq!(made[0].target_key, "Approval");
        let entry = generated().expect("the unit should generate").module;
        let declared = configure::parse_toml(&format!(
            "[service]\nname = \"xmip\"\ncluster_name = \"c\"\nnode_name = \"n\"\n\n{entry}"
        ))
        .expect("the generated entry should read")
        .modules;
        let cluster: toml::Table = crate::reference_environment::CLUSTER
            .parse()
            .expect("the cluster's file should be TOML");
        let modules = cluster["modules"]
            .as_array()
            .expect("the cluster should list [[modules]]");
        let module = modules
            .iter()
            .find(|module| module["name"].as_str() == Some(ORIGIN.module))
            .expect("the cluster should declare the unit's module");
        assert_eq!(
            module["manifest"]["entrypoint"]["library_path"].as_str(),
            declared[0].manifest.entrypoint.library(),
            "the cluster names the library as the generator does"
        );
    }
}
