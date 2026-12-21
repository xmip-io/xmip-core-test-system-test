//! Difficulty: how hard the System Tests lean on the estate.
//!
//! Normal varies the offered traffic. Brutal, Chaos and Panic share the
//! adaptive load and exercise invalid input and rejected delivery. Only
//! Chaos and Panic disrupt connections and node processes.
//!
//! The level is one thing read once — `XMIP_SYSTEM_TEST_STRESS` for a roll,
//! a constant in a test — so a scenario asks the level for its numbers and
//! never carries its own idea of "hard". Chaos is the default for a new roll;
//! Panic is an explicitly selected escalation (ADR-0059, amendment 2026-12-16).

use crate::headroom::Headroom;
use crate::verdict::Contract;

/// How hard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stress {
    /// Everyday traffic without injected faults.
    Normal,
    /// Maximum sustainable load with bad input and rejected sends.
    Brutal,
    /// Brutal traffic; isolated five-second message-node outages separated by
    /// 20–40 healthy seconds. Storage outages alternate; Operations stays available.
    Chaos,
    /// Brutal traffic with overlapping random crashes and widespread outages.
    Panic,
}

impl Stress {
    /// Every level's name, in order. A surface that takes a level offers this
    /// set and names it when it refuses one (ADR-0055).
    pub const NAMES: [&'static str; 4] = ["normal", "brutal", "chaos", "panic"];

    /// Only an omitted level defaults to Chaos.
    ///
    /// # Errors
    /// An explicit invalid setting is refused before any nodes are started.
    pub fn from_env() -> Result<Self, crate::Error> {
        match std::env::var("XMIP_SYSTEM_TEST_STRESS") {
            Ok(raw) => Self::level(&raw),
            Err(std::env::VarError::NotPresent) => Ok(Self::Chaos),
            Err(std::env::VarError::NotUnicode(_)) => Err(crate::Error::refused(
                "REFUSED: XMIP_SYSTEM_TEST_STRESS must be text",
            )),
        }
    }

    /// The same level names apply to the roll, cluster and node commands.
    ///
    /// # Errors
    /// An unknown name is refused with the available choices.
    pub fn level(value: &str) -> Result<Self, crate::Error> {
        Self::parse(value).ok_or_else(|| {
            crate::Error::refused(format!(
                "REFUSED: no stress level is called {value}; the levels are {}",
                Self::NAMES.join(", ")
            ))
        })
    }

    /// The level a name means, case-insensitively.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        let name = name.trim();
        [Self::Normal, Self::Brutal, Self::Chaos, Self::Panic]
            .into_iter()
            .find(|level| level.name().eq_ignore_ascii_case(name))
    }

    /// The level's name, as the board and a scope show it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Brutal => "brutal",
            Self::Chaos => "chaos",
            Self::Panic => "panic",
        }
    }

    /// What every fault rate is multiplied by, saturating at [`MAX_RATE`].
    #[must_use]
    pub const fn fault_multiplier(self) -> u8 {
        match self {
            Self::Normal | Self::Brutal => 0,
            Self::Chaos | Self::Panic => 10,
        }
    }

    /// Exercise bad input and send rejection independently of node failures.
    #[must_use]
    pub const fn rejects(self) -> bool {
        !matches!(self, Self::Normal)
    }

    /// Real documents dropped per configured Receive Location in each served round.
    #[must_use]
    pub const fn documents_per_round(self) -> usize {
        match self {
            Self::Normal => 1,
            Self::Brutal | Self::Chaos | Self::Panic => 16,
        }
    }

    /// How many pairs a schedule runs at once. `brutal` drove every core
    /// until 2026-09-11 and drives the cores within the [`Headroom`] since:
    /// half of what was free when the tests started.
    ///
    #[must_use]
    pub fn workers(self) -> usize {
        match self {
            Self::Normal => 1,
            Self::Brutal | Self::Chaos | Self::Panic => Headroom::current().cores(),
        }
    }

    /// How many rounds a test at this level drives.
    #[must_use]
    pub const fn rounds(self) -> u64 {
        match self {
            Self::Normal => 3,
            Self::Brutal | Self::Chaos | Self::Panic => 60,
        }
    }

    /// The payload sizes a level cycles through, one per round, in bytes.
    /// The larger levels sit on the sizes protocols break on: a datagram's
    /// MTU either side, the UDP maximum, sixty-four kibibytes plus one where
    /// a sixteen-bit length rolls over, and a mebibyte.
    #[must_use]
    pub const fn sizes(self) -> &'static [usize] {
        match self {
            Self::Normal => &[64, 1_000, 3_000],
            Self::Brutal | Self::Chaos | Self::Panic => &[
                0,
                1,
                255,
                256,
                1_472,
                1_473,
                65_507,
                65_536,
                65_537,
                1 << 20,
            ],
        }
    }

    /// The size this level uses in `round`, cycling through [`Self::sizes`].
    #[must_use]
    pub fn size_for(self, round: u64) -> usize {
        let sizes = self.sizes();
        sizes[usize::try_from(round % sizes.len() as u64).unwrap_or(0)]
    }
}

/// The highest rate a fault rule reaches under any multiplier: nine rounds in
/// ten, so a pair is never red every round and the board still moves.
pub const MAX_RATE: u8 = 90;

/// A rate under a level: multiplied and capped.
#[must_use]
pub fn scaled_rate(rate: u8, stress: Stress) -> u8 {
    rate.saturating_mul(stress.fault_multiplier()).min(MAX_RATE)
}

/// The payloads that break protocols, by name: the empty one, a single byte,
/// every byte value in order, a run of NULs, high bytes only, a CRLF storm,
/// and the sizes in [`Stress::sizes`] filled with a pattern a truncation or a
/// reorder would show. `ceiling` drops those a transport declares it cannot
/// carry — the caller judges those separately, as a refusal with a reason.
#[must_use]
pub fn edge_payloads(ceiling: Option<usize>) -> Vec<(&'static str, Vec<u8>)> {
    let mut named: Vec<(&'static str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("one byte", vec![0x2a]),
        ("every byte", (0..=255).collect()),
        ("nul run", vec![0; 512]),
        ("high bytes", vec![0xff; 512]),
        ("crlf storm", b"\r\n".repeat(400)),
        ("mtu minus one", patterned(1_471)),
        ("mtu", patterned(1_472)),
        ("mtu plus one", patterned(1_473)),
        ("udp maximum", patterned(65_507)),
        ("sixteen bits plus one", patterned(65_537)),
        ("a mebibyte", patterned(1 << 20)),
    ];
    if let Some(limit) = ceiling {
        named.retain(|(_, bytes)| bytes.len() <= limit);
    }
    named
}

/// `len` bytes that a truncation, a reorder or a duplicate would change:
/// each byte is its offset folded, so no two neighboring runs repeat.
#[must_use]
pub fn patterned(len: usize) -> Vec<u8> {
    (0..len)
        .map(|at| u8::try_from((at * 31 + at / 251) % 256).unwrap_or(0))
        .collect()
}

/// A payload of about `size` bytes that still holds `contract` — the `HeavyPayload`
/// test's large payloads at the level's sizes — so a hard round proves
/// the contract at size as well as the bytes.
#[must_use]
pub fn payload(contract: Contract, size: usize) -> Vec<u8> {
    if size == 0 {
        return contract.payload();
    }
    crate::heavy_payload::large_payload(contract, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_levels_order_and_name_themselves() {
        assert!(Stress::Normal < Stress::Brutal);
        assert!(Stress::Brutal < Stress::Chaos);
        assert!(Stress::Chaos < Stress::Panic);
        assert_eq!(Stress::parse("NORMAL"), Some(Stress::Normal));
        assert_eq!(Stress::parse("nope"), None);
        for unknown in ["", "typo", "realistic"] {
            let error = Stress::level(unknown).expect_err("no fallback to Chaos");
            assert!(error.to_string().contains(&Stress::NAMES.join(", ")));
        }
        assert_eq!(Stress::Brutal.name(), "brutal");
        assert_eq!(Stress::parse("CHAOS"), Some(Stress::Chaos));
        assert_eq!(Stress::parse("PANIC"), Some(Stress::Panic));
        assert_eq!(
            Stress::Chaos.fault_multiplier(),
            Stress::Panic.fault_multiplier()
        );
    }

    #[test]
    fn the_levels_stay_within_the_headroom() {
        let _held = crate::headroom::held();
        let headroom = Headroom::current();
        assert_eq!(Stress::Brutal.workers(), headroom.cores());
        assert_eq!(Stress::Normal.workers(), 1);
    }

    #[test]
    fn rates_scale_and_cap() {
        assert_eq!(scaled_rate(5, Stress::Normal), 0);
        assert_eq!(scaled_rate(5, Stress::Brutal), 0);
        assert_eq!(scaled_rate(50, Stress::Chaos), MAX_RATE);
    }

    #[test]
    fn sizes_cycle_by_round_and_edges_respect_a_ceiling() {
        assert_eq!(Stress::Brutal.size_for(0), 0);
        assert_eq!(Stress::Brutal.size_for(10), 0);
        assert_eq!(Stress::Brutal.size_for(4), 1_472);
        let all = edge_payloads(None);
        assert_eq!(all.len(), 12);
        let small = edge_payloads(Some(65_507));
        assert!(small.iter().all(|(_, bytes)| bytes.len() <= 65_507));
        assert_eq!(small.len(), 10);
        assert_ne!(patterned(300)[..150], patterned(300)[150..]);
    }
}
