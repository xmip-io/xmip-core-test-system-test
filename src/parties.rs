//! The Parties the System Tests trade with, and which transports each is on
//! (ADR-0019; ADR-0028, amendments 2026-10-06 and 2026-10-13).
//!
//! The owner, 2026-10-13, watching a run that had one: *You have not
//! Implemented more Parties than Party-X.* The Parties are the System Tests'
//! configuration's `[[parties]]`, read by `configure`'s one reading of them
//! (`configure::party`); nothing here names one. The [`Spread`] puts each
//! on its share of the transports in both directions: a Party sends into
//! the Receive Locations of every transport whose place in the list falls
//! to it, and is delivered to over the transports of the next Party's share,
//! so no Party sends and receives over the same transports and every Party
//! is on both sides. Each stream of a transport — each content contract — is
//! that Party's. The identity a Party presents is its first.

use std::sync::LazyLock;

use configure::PartyConfiguration;
use xcore::{PartyId, Purpose};

use crate::Error;
use crate::exchange::{RoundTrip, all_transports};
use crate::reference_environment::CLUSTER;

/// The Parties a configuration declares, sound, and the Send Ports that
/// deliver to each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parties {
    parties: Vec<PartyConfiguration>,
    delivered: Vec<(String, String)>,
}

impl Parties {
    /// The Parties `source` declares, by `configure`'s reading, and each
    /// Send Port its Applications design that names the Party it delivers
    /// to.
    ///
    /// # Errors
    /// When the text does not read, a Party is unsound, or none is declared:
    /// the System Tests have no far end without one.
    pub fn of(source: &str) -> Result<Self, Error> {
        let parties = configure::party::parties(source).map_err(Error::told)?;
        let problems = configure::party::problems(&parties);
        if !problems.is_empty() {
            return Err(Error::told(problems.join("; ")));
        }
        if parties.is_empty() {
            return Err(Error::refused("the configuration declares no [[parties]]"));
        }
        let applications = configure::applications(source).map_err(Error::told)?;
        let delivered = configure::presenting::ports_delivering(&applications);
        Ok(Self { parties, delivered })
    }

    /// Each Send Port that names the Party it delivers to, by its name —
    /// the endpoint a node binding it as its own Location draws — and that
    /// Party's (`configure::presenting::ports_delivering`; ADR-0052,
    /// amendment 2026-12-09).
    #[must_use]
    pub fn delivered(&self) -> &[(String, String)] {
        &self.delivered
    }

    /// The Parties of the System Tests' own configuration, read once.
    ///
    /// # Panics
    /// When the shipped configuration declares none or an unsound one;
    /// `the_shipped_configuration_declares_sound_parties` holds it.
    #[must_use]
    #[expect(
        clippy::expect_used,
        reason = "the configuration is compiled in, and a test holds its Parties sound"
    )]
    pub fn configured() -> &'static Self {
        static READ: LazyLock<Parties> = LazyLock::new(|| {
            Parties::of(CLUSTER).expect("the shipped [[parties]] should read sound")
        });
        crate::reference_environment::parties().unwrap_or_else(|| &READ)
    }

    /// Every Party, in the order written.
    #[must_use]
    pub fn all(&self) -> &[PartyConfiguration] {
        &self.parties
    }

    /// Their names, in the order written.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.parties
            .iter()
            .map(|party| party.name.as_str())
            .collect()
    }

    /// The place of the Party that holds the identity `presented` under
    /// `mechanism` for `purpose`, if one does: what a Receive Location
    /// resolves a proven claim to.
    #[must_use]
    pub fn holding(&self, mechanism: &str, purpose: Purpose, presented: &str) -> Option<usize> {
        configure::party::place_holding(&self.parties, mechanism, purpose, presented)
    }

    /// The identifier the Party at `place` is written with.
    ///
    /// # Panics
    /// Where it has none: [`Parties::of`] refuses such a Party.
    #[must_use]
    #[expect(
        clippy::expect_used,
        reason = "`Parties::of` refuses a Party without its id, so every one held has it"
    )]
    pub fn id(&self, place: usize) -> PartyId {
        self.at(place).id.expect("a sound Party should have its id")
    }

    /// The Party at `place`.
    #[must_use]
    pub fn at(&self, place: usize) -> &PartyConfiguration {
        &self.parties[place % self.parties.len()]
    }

    /// These Parties spread over `transports`, in that order.
    #[must_use]
    pub fn spread<S: AsRef<str>>(&self, transports: &[S]) -> Spread {
        Spread {
            parties: self.clone(),
            transports: transports
                .iter()
                .map(|one| one.as_ref().to_string())
                .collect(),
        }
    }

    /// These Parties spread over every transport the System Tests drive.
    #[must_use]
    pub fn over_every_transport(&self) -> Spread {
        // Only their names are read: no round trip runs, so no folder is made.
        let names: Vec<&str> = all_transports(std::path::PathBuf::new())
            .iter()
            .map(|transport| transport.transport())
            .collect();
        self.spread(&names)
    }
}

/// The configuration's Parties spread over `transports`, in their order:
/// what a schedule or a relay judges each pair's Party by.
#[must_use]
pub fn spread_over(transports: &[Box<dyn RoundTrip>]) -> Spread {
    let names: Vec<&str> = transports.iter().map(|one| one.transport()).collect();
    Parties::configured().spread(&names)
}

/// Which Party is on which transport, on each side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spread {
    parties: Parties,
    transports: Vec<String>,
}

impl Spread {
    /// The Parties spread.
    #[must_use]
    pub const fn parties(&self) -> &Parties {
        &self.parties
    }

    /// The transports spread over, in order.
    #[must_use]
    pub fn transports(&self) -> &[String] {
        &self.transports
    }

    fn place(&self, transport: &str) -> usize {
        self.transports
            .iter()
            .position(|one| one == transport)
            .unwrap_or_default()
    }

    /// The place of the Party that sends into the Receive Locations of
    /// `transport`.
    #[must_use]
    pub fn sender(&self, transport: &str) -> usize {
        self.place(transport) % self.parties.parties.len()
    }

    /// The place of the Party the Send Locations of `transport` deliver to:
    /// the next Party's, so a Party receives over other transports than it
    /// sends over.
    #[must_use]
    pub fn receiver(&self, transport: &str) -> usize {
        (self.place(transport) + 1) % self.parties.parties.len()
    }

    /// The transports the Party at `place` sends over.
    #[must_use]
    pub fn sends(&self, place: usize) -> Vec<&str> {
        self.over(place, |transport| self.sender(transport))
    }

    /// The transports the Party at `place` is delivered to over.
    #[must_use]
    pub fn receives(&self, place: usize) -> Vec<&str> {
        self.over(place, |transport| self.receiver(transport))
    }

    fn over(&self, place: usize, whose: impl Fn(&str) -> usize) -> Vec<&str> {
        self.transports
            .iter()
            .map(String::as_str)
            .filter(|transport| whose(transport) == place)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    #[test]
    fn the_shipped_configuration_declares_sound_parties() {
        let parties = Parties::of(CLUSTER).expect("the shipped Parties should be sound");
        assert!(
            parties.all().len() > 1,
            "several Parties (ADR-0028, 2026-10-06)"
        );
        assert_eq!(&parties, Parties::configured());
        for (place, party) in parties.all().iter().enumerate() {
            let first = &party.identities[0];
            assert_eq!(
                parties.holding(&first.mechanism, first.purpose, &first.value),
                Some(place)
            );
        }
        assert_eq!(
            parties.holding("mutual-tls", Purpose::Receive, "CN=nobody"),
            None
        );
        assert_matches!(
            Parties::of("[service]\nname = \"n\"\n"),
            Err(_),
            "none is refused"
        );
    }

    #[test]
    fn every_party_is_on_both_sides_over_several_transports_never_the_same() {
        let spread = Parties::configured().over_every_transport();
        let count = spread.parties().all().len();
        let mut sent = Vec::new();
        for place in 0..count {
            let (sends, receives) = (spread.sends(place), spread.receives(place));
            assert!(
                sends.len() > 1 && receives.len() > 1,
                "{place}: several each way"
            );
            assert!(sends.iter().all(|transport| !receives.contains(transport)));
            sent.extend(sends);
        }
        sent.sort_unstable();
        let mut every: Vec<&str> = spread.transports().iter().map(String::as_str).collect();
        every.sort_unstable();
        assert_eq!(sent, every, "each transport has one sending Party");
    }

    #[test]
    fn a_spread_is_by_place_in_the_list_of_transports() {
        let parties = Parties::configured();
        let spread = parties.spread(&["a", "b", "c"]);
        assert_eq!(
            (spread.sender("a"), spread.receiver("a")),
            (0, 1 % parties.all().len())
        );
        assert_eq!(spread.sender("c"), 2 % parties.all().len());
        assert_eq!(spread.sends(0)[0], "a");
    }
}
