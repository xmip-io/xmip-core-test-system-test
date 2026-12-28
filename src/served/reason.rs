//! Why a node the run started did not come up, in the node's own words. It
//! says each failure on its error output, which the run keeps beside its
//! configuration ([`LOG`]). Until 2026-12-28 the run said only that the node
//! never accepted work, and the reason stood in the audit alone (open
//! problem 720).

use std::path::Path;

use crate::chaos::NO_REASON;

/// What a node says on its error output, beside its configuration.
pub(super) const LOG: &str = "console-errors.log";

/// The last thing the node configured at `configuration` said on its error
/// output, or that it said nothing there.
pub(super) fn of(configuration: &Path) -> String {
    std::fs::read_to_string(configuration.with_file_name(LOG))
        .ok()
        .and_then(|said| {
            let last = said.lines().rfind(|line| !line.trim().is_empty())?;
            Some(last.trim().to_string())
        })
        .unwrap_or_else(|| NO_REASON.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::scratch;

    #[test]
    fn a_node_that_did_not_start_is_quoted_and_a_silent_one_is_said_to_be() {
        let area = scratch("served-reason");
        let configuration = area.join("node.xmip");
        assert_eq!(of(&configuration), NO_REASON);
        let said = "an earlier word\nxmip-service: Address already in use\n\n";
        std::fs::write(area.join(LOG), said).expect("its errors should be written");
        assert_eq!(of(&configuration), "xmip-service: Address already in use");
    }
}
