//! What a roll was started with, published beside the snapshot under `[run]`
//! (the owner, 2026-09-19: the run says what it was started with). The roll
//! fills it once per publication; its shape is `observe::Run`'s.

use std::fmt;

use observe::Run;

use crate::parties::Spread;
use crate::real::RealNode;
use crate::roster::Roster;
use crate::scenario::SCENARIOS;
use crate::stress::Stress;

/// The test a run that reads every node runs: the configured flows, with
/// real documents (`carried.rs`; ADR-0028, amendment 2026-11-11).
pub const CARRIED: &str = "Carried";

/// The run of `cluster` driving the `chosen` scenarios (none chosen is every
/// one) over the nodes of `roster` at `stress`, those named in `real` read
/// where they answered and the rest simulated, run as `runs_as`
/// (`environment::PROCESS` or `environment::VIRTUAL_MACHINE`): the tests by
/// the names a person asks for them — [`CARRIED`] alone where it is
/// `served_only`, every node read — and what each node was started with,
/// its roles and its Node capabilities. The shape is `observe::Run`'s; this
/// only fills it.
#[must_use]
pub fn started(
    cluster: &str,
    (chosen, served_only): (&[String], bool),
    roster: &Roster,
    stress: Stress,
    (real, runs_as): (&[String], &str),
) -> Run {
    let scenarios: Vec<&str> = if chosen.is_empty() {
        SCENARIOS.to_vec()
    } else {
        chosen.iter().map(String::as_str).collect()
    };
    let tests = if served_only {
        vec![CARRIED.to_string()]
    } else {
        scenarios.into_iter().map(test_name).collect()
    };
    let names = roster.names();
    Run {
        cluster: cluster.to_string(),
        tests,
        nodes: names.iter().map(ToString::to_string).collect(),
        roles: names
            .iter()
            .map(|name| roster.capability(name).entry(name))
            .collect(),
        capabilities: names
            .iter()
            .map(|name| roster.capability(name))
            .zip(&names)
            .filter(|(capability, _)| !capability.declared().is_empty())
            .map(|(capability, name)| capability.declared_entry(name))
            .collect(),
        stress: stress.name().to_string(),
        real: real.to_vec(),
        runs_as: runs_as.to_string(),
    }
}

/// The line that says which nodes are real and where each answered, and
/// that the rest are simulated; none where every node is simulated, as on
/// one computer (ADR-0028, amendment 2026-10-21).
#[must_use]
pub fn found(real: &[RealNode]) -> Option<String> {
    if real.is_empty() {
        return None;
    }
    let named = fmt::from_fn(|out| {
        for (at, node) in real.iter().enumerate() {
            let between = if at == 0 { "" } else { ", " };
            write!(out, "{between}{} at {}", node.name, node.address)?;
        }
        Ok(())
    });
    Some(format!(
        "  real, each read where it answers — on a virtual machine or in a container of its \
         own, or started here as xmip-service: {named}; the rest simulated"
    ))
}

/// The first lines of a run: the level, the cluster and the roster its
/// cluster file declares, and the Parties it trades with, each with how
/// many transports it sends in over and is delivered to over (ADR-0028,
/// amendment 2026-10-13). Where the nodes declare no stage, that is said
/// here rather than left to be noticed. The board clears a live terminal
/// every round; a redirected log keeps these lines, and the `[run]` table of
/// every snapshot carries the same answer of the nodes.
#[must_use]
pub fn announced(cluster: &str, stress: Stress, roster: &Roster, spread: &Spread) -> Vec<String> {
    let mut lines = vec![format!(
        "roll at {} as cluster {cluster}: {}",
        stress.name(),
        roster.describe()
    )];
    if !roster.is_empty() {
        lines.push(format!("  roster: {}", roster.text()));
    }
    let parties = fmt::from_fn(|out| {
        for (place, party) in spread.parties().all().iter().enumerate() {
            let between = if place == 0 { "" } else { ", " };
            let (sends, receives) = (spread.sends(place).len(), spread.receives(place).len());
            write!(out, "{between}{} ({sends} in, {receives} out)", party.name)?;
        }
        Ok(())
    });
    lines.push(format!(
        "  parties, by the transports each sends in and is delivered to over: {parties}"
    ));
    lines
}

/// The test a person knows for a scenario: `round-trip` is `RoundTrip`, the
/// map `Xmip/New-XmipSystemTestEnvironment.ps1` keeps the other way round.
fn test_name(scenario: &str) -> String {
    let mut name = String::with_capacity(scenario.len());
    for word in scenario.split('-') {
        let mut letters = word.chars();
        if let Some(first) = letters.next() {
            name.push(first.to_ascii_uppercase());
            name.push_str(letters.as_str());
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::{PROCESS, VIRTUAL_MACHINE};
    use crate::support::{path, test_cluster};

    #[test]
    fn a_run_names_its_tests_and_what_each_node_was_started_with() {
        let cluster = test_cluster();
        // The third declares nothing: a bare name in the roster.
        let [first, second, bare] = path(&cluster);
        let roles = [
            format!("{first}=receiving"),
            format!("{second}=work-processing+sending"),
            bare.to_string(),
        ];
        let roster = Roster::parse(&roles.join(","))
            .expect("the roster should be well formed")
            .declared(
                first,
                node::Capability::parse("receiving")
                    .and_then(|roles| roles.with_declared(&[node::ONLINE.to_string()]))
                    .expect("receiving and online should be declared"),
            );
        let c = cluster.name.as_str();
        let run = started(
            c,
            (&["round-trip".to_string()], false),
            &roster,
            Stress::Chaos,
            (&[first.to_string()], VIRTUAL_MACHINE),
        );
        assert_eq!(run.real, [first], "the real nodes are said apart");
        assert_eq!(run.runs_as, "VirtualMachine", "the switch's own word");
        assert_eq!(run.tests, ["RoundTrip"]);
        assert_eq!(run.nodes, [first, second, bare]);
        assert_eq!(run.roles, roles);
        assert_eq!(run.capabilities, [format!("{first}=online")]);
        assert_eq!((run.cluster.as_str(), run.stress.as_str()), (c, "chaos"));

        let every = started(
            c,
            (&[], false),
            &Roster::default(),
            Stress::Normal,
            (&[], PROCESS),
        );
        assert!(
            every.real.is_empty() && found(&[]).is_none(),
            "all simulated"
        );
        assert_eq!(every.runs_as, "Process");
        assert_eq!(
            every.tests,
            [
                "RoundTrip",
                "LowLatency",
                "HeavyPayload",
                "Retention",
                "Filing",
                "ExclusiveClaim",
                "DailyBacklog"
            ]
        );
        let served = started(c, (&[], true), &roster, Stress::Normal, (&[], PROCESS));
        assert_eq!(served.tests, [CARRIED], "a served run lists only Carried");
    }
}
