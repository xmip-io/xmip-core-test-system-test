//! What a node raises and who hears it: the Events of its stages, and the
//! Event subscriptions its hub holds (ADR-0065, amendment 2026-09-29).
//!
//! Every node subscribes one Party twice in its own process — declared
//! here, by name, as [`operations`] — through the cluster's hub and
//! nothing of its own: it hears every Event on the node and is called back
//! ([`xcluster::delivery::listener::Listener`]), and it hears the failures and is
//! drained each round. A subscriber is the Party its proven caller resolves
//! to, never one it names (ADR-0019, amendment 2026-11-11): the node's
//! process runs as the run's account, which the operating system names,
//! and [`operations`] is declared holding that account as its
//! `peer-credentials` identity, the run's to know only once it runs, as the
//! operators the served cluster lists are; the runtime's one rule,
//! `runtime::plane::caller::subscriber`, proves it. One account resolves to
//! one Party, so the failures are heard by operations too (ADR-0065,
//! amendment 2026-11-11). Each round the
//! node raises one Event per stage it serves whose standing changed — a
//! failure when more of its pairs fail than the round before, a success
//! when fewer — so a steady node is quiet and a stirring one is heard. Each
//! round it records what its hub holds in its snapshot, which the cluster
//! and the roll publish as the node's Event subscriptions. They are real
//! ones: one paused in the hub is seen to fill, and one removed is seen gone.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use identity_party::authorize::PartyPolicy;

use identity::authenticate::mechanism;
use node::{Capability, Stage};
use observe::{Health, Snapshot};
use party::{Identity, Party, PartyKind};
use runtime::parties::Parties;
use xaudit::program_audit::ProgramAudit;
use xcluster::delivery::hub::{EventSubscription, Hub};
use xcluster::delivery::listener::Listener;
use xcore::PartyId;
use xevent::Event;
use xevent::filter::Filter;
use xevent::outcome::Outcome;

use crate::{Error, process_audit};

/// The Party that hears a node's Events, as the System Tests declare it: its
/// identifier and the name an operator reads it by, here and nowhere else.
#[must_use]
pub fn operations() -> Party {
    Party::new(
        PartyId::new(0x0199_8a23_3ee9_7000_8000_0000_0000_0001),
        PartyKind::Service,
        "operations",
    )
}

/// The Parties a node's subscriber is resolved through: [`operations`],
/// holding as its `peer-credentials` identity the account the run's
/// processes run as, the operating system's word; none where it names
/// none, and then the subscribe is refused.
fn subscribing() -> Parties {
    let held = runtime::plane::local::running_as().map(|account| {
        operations().with(Identity::receiving(mechanism::peer_credentials(), account))
    });
    Parties(held.into_iter().collect())
}

/// How many Events each queue holds: small, so a paused one is seen to fill.
const CAPACITY: usize = 64;

/// A node's eventing.
pub struct Eventing {
    node: String,
    stages: Vec<Stage>,
    /// The subscription called back on every Event, held while the node
    /// runs.
    listening: Option<Listener>,
    drained: Option<EventSubscription>,
    failing: BTreeMap<Stage, usize>,
}

impl fmt::Debug for Eventing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Eventing")
            .field("node", &self.node)
            .field("stages", &self.stages)
            .field("listening", &self.listening.is_some())
            .field("drained", &self.drained.is_some())
            .field("failing", &self.failing)
            .finish()
    }
}

impl Eventing {
    /// The node at `node` subscribes as the Party its account proves to be,
    /// which the System Tests, the program hosting the hub, allow by handing
    /// the hub their policy: being in their process admits nobody (ADR-0065,
    /// amendment 2026-09-26). A subscription refused is audited as the
    /// failure to `subscribe`, and the node runs on without it.
    #[must_use]
    pub fn start(node: &str, capability: &Capability, audit: &ProgramAudit) -> Self {
        let hub = Hub::process();
        hub.authorize_by(vec![Arc::new(
            PartyPolicy::new().allow(operations().party_id),
        )]);
        let parties = subscribing();
        let subscribed = |filter: Filter| {
            runtime::plane::caller::subscriber(&parties, &filter, audit)
                .map_err(Error::told)
                .and_then(|subscriber| {
                    hub.subscribe(subscriber, filter, CAPACITY)
                        .map_err(Error::of)
                })
        };
        let listening = subscribed(Filter::everything().beneath(node))
            .and_then(|subscription| subscription.listen(|_| {}).map_err(Error::of));
        let drained = subscribed(Filter::everything().ending(Outcome::Failure).beneath(node));
        let failed = |problem: &Error| process_audit::fail(audit, "subscribe", problem);
        let listening = listening.inspect_err(failed).ok();
        let drained = drained.inspect_err(failed).ok();

        Self {
            node: node.to_string(),
            stages: capability.stages(),
            listening,
            drained,
            failing: BTreeMap::new(),
        }
    }

    /// One round: raise what changed, drain the failures, and record what
    /// the hub holds in `snapshot`.
    pub fn round(&mut self, snapshot: &mut Snapshot) {
        let hub = Hub::process();
        // The stages lent out while each raises, and given back.
        let stages = std::mem::take(&mut self.stages);
        for &stage in &stages {
            self.raise(hub, snapshot, stage);
        }
        self.stages = stages;

        if let Some(drained) = &self.drained {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the failures are drained to be counted delivered; the hub's keeping \
                          thread audits what a drain hands over"
            )]
            let _ = drained.next(Duration::ZERO, CAPACITY);
        }
        if self
            .drained
            .as_ref()
            .is_some_and(EventSubscription::is_closed)
        {
            self.drained = None;
        }

        for subscription in hub.standing(&self.node) {
            snapshot.record_event_subscription(subscription);
        }
        snapshot.clear_unheard(&self.node);
        for unheard in hub
            .unheard()
            .into_iter()
            .filter(|gone| gone.by == self.node)
        {
            snapshot.record_unheard(unheard);
        }
    }

    /// An Event for `stage` when its failing pairs changed since the round
    /// before: its pairs read beneath each kind on it (`Stage::begins`;
    /// ADR-0027, amendment 2026-12-09), raised at the node, its type saying
    /// the stage.
    fn raise(&mut self, hub: &Hub, snapshot: &Snapshot, stage: Stage) {
        let records: Vec<_> = stage
            .begins(&self.node)
            .iter()
            .flat_map(|at| snapshot.health(at))
            .collect();
        let failing = records
            .iter()
            .filter(|record| record.health == Health::Done)
            .count();
        let before = self.failing.insert(stage, failing).unwrap_or(0);
        if records.is_empty() || failing == before {
            return;
        }
        let outcome = if failing > before {
            Outcome::Failure
        } else {
            Outcome::Success
        };
        #[expect(
            clippy::let_underscore_must_use,
            reason = "how many subscriptions took it is the hub's to count: the snapshot \
                      records what each one holds"
        )]
        let _ = hub.publish(
            Event::completed(stage, outcome, self.node.clone())
                .saying("pairs", records.len().to_string())
                .saying("failing", failing.to_string()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use action::Act;
    use audit_file::FileSink;
    use audit_file::temporary::Folder;
    use observe::{HealthRecord, PauseState};

    fn record(scope: &str, health: Health) -> HealthRecord {
        HealthRecord {
            scope: scope.to_string(),
            health,
            severity: 0,
            evidence: String::new(),
            observed_unix_nanos: 1,
        }
    }

    #[test]
    fn a_node_publishes_its_event_subscriptions_as_its_hub_holds_them() {
        // Removed once audit's keeper kept what the subscriptions handed it.
        let shared = Folder::new("system-test-eventing");
        let cluster = crate::support::test_cluster();
        let receiving = &cluster.with_role("receiving").name;
        let node = format!("{}/node/{receiving}", cluster.scope());
        let node = node.as_str();
        let audit = ProgramAudit::new(
            "xmip-system-test-eventing-test",
            Some(FileSink::new(&*shared)),
        );
        let mut eventing =
            Eventing::start(node, &Capability::of(&[node::NodeRole::Receiving]), &audit);

        let mut first = Snapshot::new();
        first.record_health(record(
            &format!("{node}/ReceiveLocation/tcp/json"),
            Health::Done,
        ));
        eventing.round(&mut first);
        let mine: Vec<_> = first.event_subscriptions().cloned().collect();
        assert_eq!(mine.len(), 2, "every Event, and the failures");
        assert!(mine.iter().all(|held| held.node == node));
        // The Party the run's account proves to be, never one the node
        // names (ADR-0019, amendment 2026-11-11).
        let party = operations().party_id.to_string();
        assert!(
            mine.iter()
                .all(|held| held.subscriber == "operations" && held.party == party),
            "{mine:?}"
        );
        let failures = mine
            .iter()
            .find(|held| held.action == "every Event ending failure")
            .expect("the failures");
        assert_eq!(failures.delivered, 1, "the failure was raised and drained");

        let hub = Hub::process();
        hub.act(failures.id, Act::Pause, "alice").expect("paused");
        let mut second = Snapshot::new();
        second.record_health(record(
            &format!("{node}/ReceiveLocation/tcp/json"),
            Health::Done,
        ));
        second.record_health(record(
            &format!("{node}/ReceiveLocation/tcp/xml"),
            Health::Done,
        ));
        eventing.round(&mut second);
        let held = second
            .event_subscriptions()
            .find(|held| held.id == failures.id)
            .expect("still there");
        assert_eq!(held.state, PauseState::Paused);
        assert_eq!(
            (held.queued, held.delivered),
            (1, 1),
            "queued, not handed over"
        );

        hub.act(failures.id, Act::Remove, "alice").expect("removed");
        let mut third = Snapshot::new();
        eventing.round(&mut third);
        assert!(
            third
                .event_subscriptions()
                .all(|held| held.id != failures.id)
        );
        assert!(eventing.drained.is_none(), "the node let go of it");
    }
}
