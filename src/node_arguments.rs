//! What a `xmip-system-test-node` was told (`src/bin/node.rs`): every flag
//! named, none by position. The cluster writes the same flags as it starts
//! one (`cluster.rs`, `capability.rs`).

use std::path::PathBuf;
use std::time::Duration;

use node::Capability;

use crate::Error;
use crate::roster::Roster;
use crate::scenario;
use crate::stress::Stress;

/// What the command line said.
#[derive(Debug)]
pub struct Arguments {
    pub name: String,
    pub shared: PathBuf,
    pub stress: Stress,
    pub rounds: u64,
    pub snapshot: PathBuf,
    pub interval: Duration,
    /// How often it beats, round or no round.
    pub beat: Duration,
    /// What this node declared (ADR-0056): its roles from `--role`, and its
    /// Node capabilities from `--capabilities`, `online` among them where it
    /// may assume the internet (ADR-0045; ADR-0056, amendment 2026-11-24).
    /// Published in its own health records, so the cluster's board shows
    /// both per node.
    pub capability: Capability,
    /// Every node of the cluster and what each declared, this one among them;
    /// empty when not told.
    pub roster: Roster,
    /// The scenarios to run this node's part of; empty means every one.
    pub scenarios: Vec<String>,
}

/// What the node prints on a refused command line: every flag, and an
/// example.
pub const USAGE: &str = "usage: node --name <name> --shared <dir> --stress <level> --rounds <n> \
     --snapshot <path> [--interval-ms <ms>] [--beat-ms <ms>] [--capabilities online+...] \
     [--role receiving,work-processing] [--nodes <name[=role+role],...>] \
     [--scenarios <scenarios>]\n\
     example: node --name RX1 --shared shared --stress calm --rounds 0 \
     --snapshot RX1.xmip --role receiving\n\
     The name is the tester's and means nothing to Xmip; --role says what the node is for.";

/// `--flag value` pairs, every required one present and well-formed.
///
/// # Errors
///
/// A flag with no value, an unknown flag, a value that does not read, a
/// required flag missing, and REFUSED for a word that is no role or no
/// scenario, naming the ones there are.
pub fn parse(args: impl Iterator<Item = String>) -> Result<Arguments, Error> {
    let mut name = None;
    let mut shared = None;
    let mut stress = None;
    let mut rounds = None;
    let mut snapshot = None;
    let mut interval = Duration::from_millis(250);
    let mut beat = Duration::from_millis(100);
    let mut declared = Vec::new();
    let mut role = Capability::none();
    let mut roster = Roster::default();
    let mut scenarios = Vec::new();

    let mut args = args.peekable();
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| Error::refused(format!("{flag} needs a value")))?;
        match flag.as_str() {
            "--name" => name = Some(value),
            "--shared" => shared = Some(PathBuf::from(value)),
            "--stress" => {
                let level = Stress::parse(&value)
                    .ok_or_else(|| Error::refused(format!("unknown stress {value}")))?;
                stress = Some(level);
            }
            "--rounds" => rounds = Some(number(&flag, &value)?),
            "--snapshot" => snapshot = Some(PathBuf::from(value)),
            "--interval-ms" => interval = Duration::from_millis(number(&flag, &value)?),
            "--beat-ms" => beat = Duration::from_millis(number(&flag, &value)?.max(1)),
            "--capabilities" => declared = crate::capability::read(&value)?,
            "--role" => role = Capability::parse(&value).map_err(Error::told)?,
            "--nodes" => roster = Roster::parse(&value)?,
            "--scenarios" => scenarios = scenario::chosen(Some(&value))?,
            other => return Err(Error::refused(format!("unknown flag {other}"))),
        }
    }

    let required = |flag: &str| Error::refused(format!("{flag} is required"));
    Ok(Arguments {
        name: name.ok_or_else(|| required("--name"))?,
        shared: shared.ok_or_else(|| required("--shared"))?,
        stress: stress.ok_or_else(|| required("--stress"))?,
        rounds: rounds.ok_or_else(|| required("--rounds"))?,
        snapshot: snapshot.ok_or_else(|| required("--snapshot"))?,
        interval,
        beat,
        capability: role.with_declared(&declared).map_err(Error::told)?,
        roster,
        scenarios,
    })
}

#[expect(
    clippy::map_err_ignore,
    reason = "the words name the flag and its value, all a person needs; the parse \
              error's own words add nothing"
)]
fn number(flag: &str, value: &str) -> Result<u64, Error> {
    value
        .parse()
        .map_err(|_| Error::refused(format!("{flag} wants a number, not {value}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use configure::fixture::test_cluster;

    /// The test cluster's receiving, work processing and sending node.
    fn path() -> [String; 3] {
        let cluster = test_cluster();
        ["receiving", "work-processing", "sending"].map(|role| cluster.with_role(role).name.clone())
    }

    fn arguments(extra: &[&str]) -> Result<Arguments, Error> {
        let [name, ..] = path();
        let snapshot = format!("{name}.xmip");
        let required = [
            "--name",
            &name,
            "--shared",
            "s",
            "--stress",
            "calm",
            "--rounds",
            "1",
            "--snapshot",
            &snapshot,
        ];
        parse(required.iter().chain(extra).map(ToString::to_string))
    }

    #[test]
    fn the_scenarios_and_the_roster_are_read_and_absent_means_every_one() {
        let bare = arguments(&[]).expect("the required flags should suffice");
        assert!(bare.scenarios.is_empty() && bare.roster.is_empty());
        assert_eq!(
            bare.beat,
            Duration::from_millis(100),
            "a beat a tenth of a second"
        );
        assert!(
            bare.capability.declares_no_stage(),
            "a node told nothing declares nothing and runs whole tests"
        );

        let [receiving, processing, sending] = path();
        let nodes =
            format!("{receiving}=receiving, {processing}=work-processing,{sending}=sending");
        let told = arguments(&[
            "--scenarios",
            "Round-Trip",
            "--nodes",
            &nodes,
            "--role",
            "receiving",
            "--capabilities",
            "online+erp-direct",
        ])
        .expect("all four should be well formed");
        assert_eq!(told.scenarios, ["round-trip"]);
        assert_eq!(told.roster.names(), [receiving, processing, sending]);
        assert_eq!(told.capability.words(), "receiving");
        assert_eq!(told.capability.declared(), ["online", "erp-direct"]);
        let refused = arguments(&["--capabilities", "Online"])
            .expect_err("a capability in capitals should be refused")
            .to_string();
        assert!(refused.contains("no Node capability"), "{refused}");
        assert_eq!(
            arguments(&["--scenarios", ""])
                .expect("empty should be every one")
                .scenarios,
            [] as [String; 0]
        );
    }

    #[test]
    fn an_unknown_scenario_or_role_is_refused_with_the_names_there_are() {
        let refusal = arguments(&["--scenarios", "round-trip,pingpong"])
            .expect_err("pingpong should be no scenario")
            .to_string();
        assert!(refusal.starts_with("REFUSED"), "{refusal}");
        assert!(
            refusal.contains("pingpong") && refusal.contains("exclusive-claim"),
            "{refusal}"
        );

        let [name, ..] = path();
        let relaying = format!("{name}=relay");
        for extra in [["--role", "relay"], ["--nodes", &relaying]] {
            let Err(refusal) = arguments(&extra) else {
                panic!("{extra:?} should be refused");
            };
            let refusal = refusal.to_string();
            assert!(refusal.starts_with("REFUSED"), "{refusal}");
            assert!(
                refusal.contains("relay")
                    && refusal.contains("receiving, work-processing, sending"),
                "{refusal}"
            );
        }
    }
}
