//! The `RoundTrip` test: one round over one transport, judged.
//!
//! A scenario, not a protocol — it runs over any [`RoundTrip`] adapter, so the
//! transport is the variable and the scenario is the constant. Send the
//! contract's Stream, take what returned, check it matches and the contract
//! holds over it. ADR-0028.
//!
//! It returns the *base* outcome of the real exchange and how many bytes moved.
//! The [`Schedule`](crate::Schedule) expands that into a verdict per message-path
//! stage — Receive, Process, Send — and injects the faults a real integration
//! suffers, since loopback itself never fails.

use stream::XmipStream;
use xcore::XmipStreamId;

use crate::exchange::{Exchange, RoundTrip};
use crate::verdict::{Contract, Outcome};

/// Run one `RoundTrip` round for one transport and one contract, and judge it.
///
/// The probe sends an actual Stream; on a clean round trip the arrived bytes are
/// rebuilt into a Stream and the real contract is run over it. Returns the base
/// outcome and the bytes that moved (zero unless delivered).
#[must_use]
pub fn round_trip(transport: &dyn RoundTrip, contract: Contract) -> (Outcome, u64) {
    round_trip_with(transport, contract, &contract.payload())
}

/// The same round with a chosen probe — a stress level's payload at the size
/// protocols break on, still holding `contract` — judged the same way: what
/// came back must equal what went out, and the contract must hold over it.
#[must_use]
pub fn round_trip_with(
    transport: &dyn RoundTrip,
    contract: Contract,
    payload: &[u8],
) -> (Outcome, u64) {
    // It round-tripped; now the contract must hold over what arrived.
    let outcome = match carried(transport, payload) {
        Ok(back) => held(contract, back),
        Err(outcome) => outcome,
    };

    let bytes = if matches!(outcome, Outcome::Delivered) {
        payload.len() as u64
    } else {
        0
    };

    (outcome, bytes)
}

/// The transport's half of a round: `payload` through `transport`, and what
/// arrived when it arrived whole. A node runs this half alone — a receiving
/// node as the arrival, an `S` node as the send — and leaves the contract to
/// the `P` node between them.
///
/// # Errors
///
/// The outcome to publish when nothing arrived whole: one-sided when the
/// transport declares it cannot carry the payload or supports one direction
/// only, failed when the exchange failed or what came back did not match.
pub fn carried(transport: &dyn RoundTrip, payload: &[u8]) -> Result<Vec<u8>, Outcome> {
    if let Some(why) = transport.refuses(payload) {
        return Err(Outcome::OneSided(why));
    }
    match transport.exchange(payload) {
        Exchange::Returned(back) if back == payload => Ok(back),
        Exchange::Returned(_) => Err(Outcome::Failed(
            "what came back did not match what was sent".to_string(),
        )),
        Exchange::OneSided(why) => Err(Outcome::OneSided(why)),
        Exchange::Failed(why) => Err(Outcome::Failed(why)),
    }
}

/// The contract's half of a round: the bytes that arrived rebuilt into a
/// Stream, and the real contract run over it.
#[must_use]
pub fn held(contract: Contract, arrived: Vec<u8>) -> Outcome {
    let arrived = XmipStream::new(
        XmipStreamId::new(1),
        arrived,
        Some(contract.representation().into()),
    );
    match contract.validate(&arrived) {
        Ok(()) => Outcome::Delivered,
        Err(why) => Outcome::Failed(format!("contract not held: {why}")),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Instant;

    use super::*;
    use crate::exchange::{FileRoundTrip, TIMEOUT, TcpRoundTrip, UdpRoundTrip, all_transports};
    use crate::schedule::{CONTRACTS, drive_each};
    use crate::stress::Stress;
    use crate::support::scratch;

    #[test]
    fn a_payload_that_makes_the_round_trip_over_file_is_delivered() {
        let dir = scratch("delivered");
        let (outcome, bytes) = round_trip(&FileRoundTrip::new(&dir), Contract::Text);

        assert_eq!(outcome, Outcome::Delivered);
        assert_eq!(bytes, Contract::Text.payload().len() as u64);
    }

    #[test]
    fn the_same_scenario_runs_over_tcp() {
        // The point of the RoundTrip adapter: one scenario, a different
        // transport underneath, no change here.
        let (outcome, _) = round_trip(&TcpRoundTrip, Contract::Bytes);

        assert_eq!(outcome, Outcome::Delivered);
    }

    #[test]
    fn a_size_limit_cannot_excuse_changed_bytes() {
        struct Corrupt;

        impl RoundTrip for Corrupt {
            fn transport(&self) -> &'static str {
                "corrupt"
            }

            fn ceiling(&self) -> Option<usize> {
                Some(1)
            }

            fn exchange(&self, _: &[u8]) -> Exchange {
                Exchange::Returned(vec![1, 0])
            }
        }

        assert!(matches!(
            probe(&Corrupt, Contract::Bytes, &[0, 1]),
            Probe::Failed(why) if why.contains("did not match")
        ));
    }

    enum Probe {
        Delivered(&'static str),
        SizeRefusal,
        ContentRefusal,
        Failed(String),
    }

    /// Only a refusal declared for this payload before sending is expected.
    /// A failed exchange always fails the test, even above a size limit.
    fn probe(transport: &dyn RoundTrip, contract: Contract, payload: &[u8]) -> Probe {
        let started = Instant::now();
        let (outcome, bytes) = round_trip_with(transport, contract, payload);
        let took = started.elapsed();
        let name = transport.transport();
        let sent = payload.len();
        assert!(
            took < TIMEOUT * 3,
            "{name}/{} took {took:?} at {sent} bytes: judged, never waited on",
            contract.name()
        );
        match outcome {
            Outcome::Delivered => {
                assert_eq!(bytes, sent as u64);
                Probe::Delivered(name)
            }
            Outcome::OneSided(why)
                if !why.is_empty() && transport.refuses(payload).as_ref() == Some(&why) =>
            {
                assert_eq!(bytes, 0);
                if transport.ceiling().is_some_and(|limit| sent > limit) {
                    Probe::SizeRefusal
                } else {
                    Probe::ContentRefusal
                }
            }
            Outcome::Failed(why) | Outcome::OneSided(why) => {
                Probe::Failed(format!("{name}/{} at {sent} bytes: {why}", contract.name()))
            }
        }
    }

    fn drive(transports: &[Box<dyn RoundTrip>], stress: Stress) -> (u64, Vec<String>) {
        let mut pending: BTreeSet<_> = transports.iter().map(|t| t.transport()).collect();
        let mut refused = 0;
        let mut content = 0;
        let mut delivered = 0;
        let mut unexplained = Vec::new();
        // Spread short connections and large Streams across the same workers.
        // Each pair still sees the entire size cycle once per pass.
        let pairs: Vec<_> = CONTRACTS
            .iter()
            .enumerate()
            .flat_map(|(phase, &contract)| {
                let offset = u64::try_from(phase).expect("contract index fits");
                transports
                    .iter()
                    .map(move |t| (t.as_ref(), contract, offset))
            })
            .collect();
        for round in 1..=stress.rounds() {
            let judged = drive_each(
                &pairs,
                stress.workers(),
                |&(transport, contract, offset)| {
                    let size = stress.size_for(round.saturating_add(offset));
                    probe(transport, contract, &crate::stress::payload(contract, size))
                },
            );
            for result in judged {
                match result {
                    Probe::Delivered(name) => {
                        pending.remove(name);
                        delivered += 1;
                    }
                    Probe::SizeRefusal => refused += 1,
                    Probe::ContentRefusal => content += 1,
                    Probe::Failed(reason) => unexplained.push(reason),
                }
            }
        }
        for name in pending {
            unexplained.push(format!("{name} delivered no probes"));
        }
        eprintln!(
            "{delivered} delivered, {refused} size refusals, {content} content refusals, {} failures",
            unexplained.len()
        );
        (refused, unexplained)
    }

    // For the runner, as the brutal sizes are: it waits about twenty seconds
    // for timeouts and opens connections fast enough to exhaust Windows's
    // ports beside a landing's other parts, which stopped two landings on
    // 2026-11-21 (open problem 89). `Start-XmipTest -Stress Chaos` drives the
    // same sizes.
    #[test]
    #[ignore = "chaos: file, tcp and udp at the edge sizes, for the runner"]
    fn chaos_sizes_are_carried_or_refused_with_a_reason() {
        let dir = scratch("round-trip-harsh");
        let transports: Vec<Box<dyn RoundTrip>> = vec![
            Box::new(FileRoundTrip::new(&dir)),
            Box::new(TcpRoundTrip),
            Box::new(UdpRoundTrip),
        ];
        let (refused, unexplained) = drive(&transports, Stress::Chaos);
        // Chaos reaches sixteen bits plus one, which no datagram carries.
        assert!(refused > 0, "udp refuses what is above its ceiling");
        assert!(
            unexplained.is_empty(),
            "not carried:\n{}",
            unexplained.join("\n")
        );
    }

    #[test]
    #[ignore = "brutal: every transport at every edge size, for the runner"]
    fn brutal_sizes_over_every_transport() {
        let dir = scratch("round-trip-brutal");
        let mut transports = all_transports(&dir);
        crate::exchange::require_available(&mut transports);
        let (_, unexplained) = drive(&transports, Stress::Brutal);
        assert!(
            unexplained.is_empty(),
            "not carried:\n{}",
            unexplained.join("\n")
        );
    }
}
