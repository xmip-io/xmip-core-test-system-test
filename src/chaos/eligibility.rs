//! Eligibility and relative frequency come from configured roles.

use super::{Chaos, Targets};

impl Chaos {
    pub(super) fn weight(&self, targets: &impl Targets, index: usize) -> usize {
        use node::NodeRole::{
            Monitoring, Operational, Receiving, Sending, Storage, WorkProcessing,
        };
        if self.reserved(targets, index) {
            return 0;
        }
        let capability = targets.capability(index);
        let roles = capability.roles();
        if roles
            .iter()
            .any(|role| matches!(role, Monitoring | Operational))
        {
            0
        } else if roles.contains(&Storage) {
            usize::from(self.storage_turn(targets) == Some(index)) * 2
        } else if roles.contains(&WorkProcessing) {
            1
        } else if roles.iter().any(|role| matches!(role, Receiving | Sending)) {
            4
        } else {
            0
        }
    }

    fn storage_turn(&self, targets: &impl Targets) -> Option<usize> {
        use node::NodeRole::{Monitoring, Operational, Storage};
        let stores: Vec<usize> = (0..self.states.len())
            .filter(|index| targets.capability(*index).roles().contains(&Storage))
            .collect();
        if stores.len() < 2 {
            return None;
        }
        let eligible: Vec<usize> = stores
            .into_iter()
            .filter(|index| {
                !targets
                    .capability(*index)
                    .roles()
                    .iter()
                    .any(|role| matches!(role, Monitoring | Operational))
            })
            .collect();
        eligible
            .iter()
            .copied()
            .find(|index| self.last_storage.is_none_or(|last| *index > last))
            .or_else(|| eligible.first().copied())
    }
}
