//! What a run drives, decided by its roster and the scenarios chosen:
//! `RoundTrip` across the cluster's nodes, the configured flows alone, or
//! the scenarios in the roll's own process.

use crate::carried::Carried;
use crate::scenario::{ROUND_TRIP, drives};
use crate::stress::Stress;
use crate::{Error, Roster};

/// Whether `RoundTrip` runs across the cluster's nodes rather than in this
/// process: it was chosen, and some node's roles serve a stage of the path.
/// A stage no node serves is REFUSED before anything is spawned, naming the
/// role that went undeclared (ADR-0056).
///
/// # Errors
///
/// REFUSED, as [`Roster::refusal`] says, where `RoundTrip` was chosen and a
/// stage of the path is served by no node.
pub fn relayed(chosen: &[String], roster: &Roster) -> Result<bool, Error> {
    if !drives(chosen, ROUND_TRIP) || !roster.serves_any_stage() {
        return Ok(false);
    }
    roster
        .refusal()
        .map_or(Ok(true), |refused| Err(Error::refused(refused)))
}

/// Whether the run reads every node and simulates none — every node started
/// as `xmip-service` or on a machine of its own — so it carries only the
/// configured flows, with real documents (`carried.rs`), and runs none of
/// the scenarios in its own process: the 86-transport matrix belongs to the
/// simulated runs and the cargo tests (the owner, 2026-11-10 22:40;
/// ADR-0028, amendment 2026-11-11). Decided by the roster alone: none of
/// its nodes simulated, and `read` the rest.
#[must_use]
pub fn served_only(simulated: &Roster, read: &[String]) -> bool {
    simulated.is_empty() && !read.is_empty()
}

/// Whether the run reads every node ([`served_only`]), refused where a
/// scenario is named for such a run ([`in_process_refused`]) or where it
/// has nothing to carry: every node read and no Receive Location placed on
/// them, so nothing would run at all — never the scenarios in the roll's
/// own process instead. `carried`, where the run drives Locations, is told
/// whether the fault every fifty seconds strikes at `stress`
/// (`Stress::rejects`).
///
/// # Errors
///
/// REFUSED, in words, as above.
pub fn reading(
    chosen: &[String],
    (simulated, read): (&Roster, &[String]),
    carried: Option<&mut Carried>,
    stress: Stress,
) -> Result<bool, Error> {
    let served = served_only(simulated, read);
    in_process_refused(chosen, served)?;
    let Some(carried) = carried else {
        return if served {
            Err(Error::refused(format!(
                "REFUSED: every node of this run is read ({}) and no Receive Location of the \
                 cluster's flows is placed on them, so there is nothing to carry; place the \
                 Applications on the nodes the environment made, or run with simulated nodes",
                read.join(", ")
            )))
        } else {
            Ok(false)
        };
    };
    carried.strike(stress.rejects());
    carried.load(stress);
    Ok(served)
}

/// Whether the scenarios `chosen` can run: in a run that reads every node
/// none can, and one named is REFUSED in words before anything starts
/// (ADR-0055); nothing named is the configured flows alone.
///
/// # Errors
///
/// REFUSED, naming the scenarios, where every node is read.
pub fn in_process_refused(chosen: &[String], served_only: bool) -> Result<(), Error> {
    if !served_only || chosen.is_empty() {
        return Ok(());
    }
    Err(Error::refused(format!(
        "REFUSED: {} cannot run where every node is read: such a run carries the cluster's \
         configured flows with real documents and nothing else; name no test, or run the \
         scenarios with simulated nodes",
        chosen.join(", ")
    )))
}
