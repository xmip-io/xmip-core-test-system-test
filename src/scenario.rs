//! The scenarios a roll and its nodes can drive, by the names
//! `XMIP_SYSTEM_TEST_SCENARIOS` and the node's `--scenarios` use.
//!
//! One list for both binaries, so the roll and a node cannot disagree on what
//! a name means. A name neither knows is REFUSED, never dropped: until
//! 2026-09-19 the roll said so on stderr and carried on, and a node ran the
//! same two tests whatever was named (the owner: *nodes run the test that was
//! named*).

use crate::Error;

/// Every scenario, in the order the board lists them.
/// Written out, not built from the constants below: `test/XmipTest.Test.ps1`
/// reads this list as text and holds `Start-XmipTest`'s test names against it.
pub const SCENARIOS: [&str; 7] = [
    "round-trip",
    "low-latency",
    "heavy-payload",
    "retention",
    "filing",
    "exclusive-claim",
    "daily-backlog",
];

/// The scenario a cluster's nodes hand from one stage to the next.
pub const ROUND_TRIP: &str = "round-trip";
/// Exclusive pickup over the cluster's shared directory.
pub const EXCLUSIVE_CLAIM: &str = "exclusive-claim";
/// The backlog drained over the cluster's shared directory.
pub const DAILY_BACKLOG: &str = "daily-backlog";

/// The scenarios named in a comma-separated list: empty when the list is
/// absent or names nothing, which means every scenario. Names are trimmed and
/// lowered.
///
/// # Errors
///
/// When a name is not a scenario: the message says REFUSED, names every
/// stranger and lists the scenarios there are.
pub fn chosen(raw: Option<&str>) -> Result<Vec<String>, Error> {
    let (mut known, mut unknown) = (Vec::new(), Vec::new());
    let names = raw.unwrap_or_default().split(',').map(str::trim);
    for name in names.filter(|name| !name.is_empty()) {
        match SCENARIOS.iter().find(|one| one.eq_ignore_ascii_case(name)) {
            Some(scenario) => known.push((*scenario).to_string()),
            None => unknown.push(name.to_ascii_lowercase()),
        }
    }
    if unknown.is_empty() {
        Ok(known)
    } else {
        Err(Error::refused(format!(
            "REFUSED: no scenario is named {}; the scenarios are {}",
            unknown.join(", "),
            SCENARIOS.join(", ")
        )))
    }
}

/// Whether the chosen list drives the named scenario: every one when nothing
/// was chosen.
#[must_use]
pub fn drives(chosen: &[String], scenario: &str) -> bool {
    chosen.is_empty() || chosen.iter().any(|name| name == scenario)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_chosen_drives_every_scenario() {
        for raw in [None, Some(""), Some(" , ")] {
            let none = chosen(raw).expect("naming nothing should be no refusal");
            assert!(none.is_empty(), "{raw:?}: {none:?}");
        }
        for scenario in SCENARIOS {
            assert!(drives(&[], scenario));
        }
        for named in [ROUND_TRIP, EXCLUSIVE_CLAIM, DAILY_BACKLOG] {
            assert!(SCENARIOS.contains(&named), "{named} is a scenario");
        }
    }

    #[test]
    fn a_list_drives_only_what_it_names() {
        let picked = chosen(Some(" Round-Trip, heavy-payload ")).expect("both should be scenarios");
        assert_eq!(picked, ["round-trip", "heavy-payload"]);
        assert!(drives(&picked, ROUND_TRIP));
        assert!(drives(&picked, "heavy-payload"));
        assert!(!drives(&picked, "low-latency"));
    }

    #[test]
    fn an_unknown_name_is_refused_with_the_names_there_are() {
        let refusal = chosen(Some("round-trip,typo"))
            .expect_err("typo should be no scenario")
            .to_string();
        assert!(refusal.starts_with("REFUSED"), "{refusal}");
        assert!(refusal.contains("typo"), "{refusal}");
        assert!(refusal.contains("daily-backlog"), "{refusal}");
    }
}
