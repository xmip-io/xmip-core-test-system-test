//! The roll's external boxes from the same environment and firewall its
//! bindings use. No machine or Party is named in the drawing code.

use configure::placed;
use node::Stage;
use observe::topology::party::External;
use xfirewall::{Direction, Place};

use crate::reference_environment::{firewall, source as selected_cluster};
use crate::roster::Roster;

pub(super) fn configured(roster: &Roster, read: &[&str]) -> Vec<External> {
    let declared: Vec<_> = roster
        .names()
        .into_iter()
        .map(|name| (name.to_string(), roster.capability(name)))
        .collect();
    // A custom roster may not carry the Reference Environment's work.
    let Ok(placements) = placed::placements(selected_cluster(), &declared) else {
        return Vec::new();
    };
    let Ok(firewall) = firewall() else {
        return Vec::new();
    };
    placements
        .iter()
        .filter(|one| read.contains(&one.node.as_str()))
        .filter_map(|placement| {
            let direction = Direction::crossing(placement.placed)?;
            let name = firewall.far_end_at(
                &placement.node,
                direction,
                &Place::Path(placement.folded()),
            )?;
            let peer = configure::ExternalPeer::of(selected_cluster(), name).ok()?;
            Some(External {
                stage: match direction {
                    Direction::Inbound => Stage::Receive,
                    Direction::Outbound => Stage::Send,
                },
                endpoint: placement.name.clone(),
                name: peer.name.clone(),
                label: peer.label(),
            })
        })
        .collect()
}
