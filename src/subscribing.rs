//! A node's Subscriptions (ADR-0013, amendments 2026-09-30 and 2026-10-03),
//! taken up from the TOML configuration it binds, as a real node takes them.
//!
//! The System Tests' `RoundTrip` test runs the Xmip Applications held as
//! sections of the Reference Environment,
//! `configuration/Common Recommended Environment.xmip` — business flows an ERP
//! runs with its Parties — each Subscription picking up one kind of
//! stream by its message type and recipient and routing it to a Send Port
//! the send stage serves (ADR-0028, amendments 2026-10-13 and 2026-11-11).
//! A pair is the round trip's
//! payload over its transport, never a stream a Subscription reads: what
//! the process stage publishes for it is the round's stream, the Parties'
//! and the ERP's own (`incoming.rs`), and that Message's own bytes are what
//! is promoted and routed, as a node promotes and routes what it took. The
//! pair's bytes ride beside it in what the node holds, and go on to the send
//! stage unchanged. Until 2026-11-11 a stream's properties routed a pair
//! whose Message carried the pair's bytes.
//! A node that declared process writes the cluster's file with the run's
//! names and the bindings that place every Application on the run's nodes,
//! read from the sections, never named here; it slices its own configuration from it as
//! deployment does (`configure::slice`), writes that into
//! `<shared>/configuration`, reads it back through the runtime's own reading
//! (`runtime::start::read`, the execution tree), and
//! routes every pair its process stage handed on through them: each pair is
//! published into the node's own Ledger as a real receive publishes — its
//! bytes a Stream in chunks, a Message, a Journey per matched Subscription
//! (`runtime::ledger::publish`) — and the runtime's pickup decides, as it
//! does on a running node, whether a pair is picked up — handed to the send
//! stage — or held, its Message kept in its Subscription's queue in the
//! Ledger, because the Subscription is paused. The node is its own embedded
//! Storage node, `<shared>/storage/<node>`: `RocksDB` for the Ledger,
//! `SQLite` for the administration database its pause is kept in, sealed
//! under a key-encryption key of the machine's key store in
//! `<shared>/keys/<node>` — so a pause, and what it holds, survives the
//! node's restart. A resume lets go of what was held, oldest first; a pair
//! handed on is released, and one that could not be is kept, Failed, until
//! a resume tries it again. Nothing here is a Subscription of its own: the
//! rows an operator sees are the runtime's, of the configuration's.

mod configured;

use std::path::Path;
use std::sync::Arc;

use std::fmt;

use action::Act;
use journey::{Received, XmipJourney, XmipJourneyState};
use message::{XmipMessage, XmipMessageSection, XmipMessageTreatment};
use observe::Snapshot;
use persist::storage::{Embedded, XmipStorage};
use route::publish;
use runtime::configured_subscription::ConfiguredSubscription;
use runtime::dead_message::Unmatched;
use runtime::ledger::{CHUNK, Publisher, write_stream};
use runtime::pickup::{Pickup, Released};
use runtime::send_step::SendStep;
use runtime::sending::Sends;
use secret::{Held, KekName};
use xaudit::origin::Origin;
use xaudit::program_audit::ProgramAudit;
use xcore::{IdGenerator, SectionId, SystemClock, UuidV7Generator, XmipMessageId, XmipStreamId};

use crate::Error;
use crate::handoff::Handoff;
use crate::incoming::{IncomingStream, IncomingStreams};
use crate::reference_environment::source as selected_cluster;
use crate::roster::Roster;

/// A node's Subscriptions, the runtime's pickup that holds them, and the
/// node's own Storage node.
pub struct Subscribing {
    /// Each Subscription's id and the Receive Location a pair it picks up
    /// is audited as published at: the first of its Application's.
    published_at: Vec<(String, String)>,
    pickup: Arc<Pickup>,
    storage: Arc<dyn XmipStorage>,
    origin: Origin,
    subscriptions: Vec<route::Subscription>,
    /// It sends nothing itself: the send stage is a node of its own.
    send: SendStep,
    sends: Sends,
    /// The cluster its sequences are named in: it names none, its Sends
    /// holding no sequence.
    cluster: String,
    /// The Parties' and the ERP's streams, and what the filters read of
    /// one: a pair is routed as the round's stream is (`incoming.rs`).
    streams: IncomingStreams,
    relayed: Vec<IncomingStream>,
}

impl fmt::Debug for Subscribing {
    /// Its cluster and what it routes by: the runtime's parts say nothing
    /// of themselves.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Subscribing")
            .field("cluster", &self.cluster)
            .field("published_at", &self.published_at)
            .field("relayed", &self.relayed.len())
            .finish_non_exhaustive()
    }
}

/// A held pair let go of to hand on, and its Journey.
#[derive(Debug)]
pub struct Picked {
    pub handoff: Handoff,
    released: Released,
    journey: XmipJourney,
}

impl Subscribing {
    /// Take up the Subscriptions of the node called `name` at `node`, which
    /// binds the `RoundTrip` Application with its Receive Location on the
    /// node the roster says receives and its Send Port on the one that
    /// sends; its Storage node kept under `shared`, its acts audited in
    /// `audit`.
    ///
    /// # Errors
    /// The configuration did not read or bind, or the Storage node did not
    /// open or could not be read: the reason, for the node to audit.
    pub fn start(
        node: &str,
        name: &str,
        roster: &Roster,
        shared: &Path,
        audit: &ProgramAudit,
    ) -> Result<Self, Error> {
        let designed = configure::applications(selected_cluster()).map_err(Error::told)?;
        let path = configured::configured(node, name, roster, shared)?;
        let text = path.display().to_string();
        let (configuration, applications, files) =
            runtime::start::read(&text).map_err(|unread| Error::told(unread.reason))?;
        let declared = configure::Declarations::new();
        let (tree, _) =
            runtime::execution_tree::build_execution_tree(configuration, &applications, &declared)
                .map_err(|report| Error::told(report.errors.join("; ")))?;
        let configured = ConfiguredSubscription::of(&applications, &files);
        let storage = storage(shared, name)?;
        let pickup = Pickup::open(node, configured, Arc::clone(&storage), Some(audit.clone()))
            .map_err(Error::told)?;
        let cluster = runtime::running::publication::cluster_location(&tree.service.cluster_name);
        let told = (None, Arc::new(SystemClock) as Arc<dyn xcore::Clock>);
        let send = SendStep::new((&cluster, node), Arc::clone(&storage), &tree.tuning, told);
        let streams = IncomingStreams::shipped()?;
        let published_at = designed
            .into_iter()
            .filter_map(|application| {
                let first = application.receive_locations.into_iter().next()?.name;
                let ids = application.subscriptions.into_iter();
                Some(ids.map(move |subscription| (subscription.id, first.clone())))
            })
            .flatten()
            .collect();
        Ok(Self {
            published_at,
            pickup,
            storage,
            origin: runtime::running::origin(Some(audit), node),
            subscriptions: tree.subscriptions,
            send,
            sends: Sends::default(),
            cluster,
            relayed: streams.routable(),
            streams,
        })
    }

    /// Route `handoff` as the node publishes it: true when a Subscription
    /// picked it up and it goes on to the send stage now, false when a
    /// paused one holds it — or none wanted it.
    ///
    /// # Errors
    /// Its Publication was not taken, in words: nothing of it is held, and
    /// it is not handed on.
    pub fn route(&self, handoff: &Handoff) -> Result<bool, Error> {
        // The round's stream is the Message published: its own bytes are
        // what is promoted and routed, as a node routes what it took.
        let round = usize::try_from(handoff.round).unwrap_or(0);
        let incoming = self
            .relayed
            .get(round % self.relayed.len().max(1))
            .ok_or_else(|| {
                Error::refused("REFUSED: the System Tests ship no stream to publish a pair as")
            })?;
        // No Work Process step runs here: the node publishes the Message a
        // Work Process would (`IncomingStreams::published`; xmip-service runs it).
        let (context, promoted) = self.streams.published(&incoming.bytes)?;
        let routing = publish(&promoted, &self.subscriptions);
        let picked = routing.matches.first();
        let location = picked
            .and_then(|one| {
                self.published_at
                    .iter()
                    .find(|(id, _)| *id == one.subscription_id)
            })
            .or_else(|| self.published_at.first())
            .map_or("", |(_, location)| location.as_str());
        let ids = UuidV7Generator;
        let stream = XmipStreamId::new(ids.next_u128());
        let mut bytes = incoming.bytes.as_slice();
        let kept =
            write_stream(self.storage.as_ref(), stream, &mut bytes, CHUNK).map_err(Error::told)?;
        let section = XmipMessageSection {
            section_id: SectionId::new(ids.next_u128()),
            name: None,
            stream: kept.stream(&self.storage, None),
            contract: None,
        };
        let message = XmipMessage::received(
            XmipMessageId::new(ids.next_u128()),
            vec![section],
            context,
            XmipMessageTreatment::default(),
        );
        let through = Publisher {
            storage: self.storage.as_ref(),
            ids: &ids,
            clock: &SystemClock,
            origin: &self.origin,
            send: &self.send,
            sends: &self.sends,
            cluster: &self.cluster,
        };
        // Published at the Location, holding no sequence there.
        let received = Received {
            location: location.to_string(),
            port: String::new(),
            origin: message.message_id().value(),
            sequences: Vec::new(),
            skips: false,
        };
        let published = runtime::ledger::publish(
            &through,
            &self.pickup,
            (location, (received, Vec::new())),
            (&message, &promoted),
            &routing,
            &Unmatched {
                promoted: Some(&promoted),
                facts: None,
            },
            || handoff.encode(),
        )
        .map_err(Error::told)?;
        // Some Message no paused Subscription holds goes on to be sent.
        let departing = published.journeys.len() > published.holding.holds().len();
        Ok(departing)
    }

    /// What a resume let go of, oldest first, as the pairs to hand on. One
    /// that cannot be read back now is read again later, and so is every
    /// one after it its Subscription let go of.
    #[must_use]
    pub fn released(&self) -> Vec<Picked> {
        let mut picked = Vec::new();
        let mut stalled: Vec<String> = Vec::new();
        for released in self.pickup.released(usize::MAX) {
            if stalled.contains(&released.subscription) {
                self.pickup.again(&released);
                continue;
            }
            match self.read_back(&released) {
                Ok(Some((handoff, journey))) => picked.push(Picked {
                    handoff,
                    released,
                    journey,
                }),
                Ok(None) => {}
                Err(_) => {
                    self.pickup.again(&released);
                    stalled.push(released.subscription);
                }
            }
        }
        picked
    }

    /// The node handed `picked` on, or could not, `handed` says: released
    /// from its queue where it was, kept Failed where not. A write the
    /// Storage node did not take leaves it to be read again.
    pub fn done(&self, picked: Picked, handed: &Result<(), Error>) {
        let Picked {
            released,
            mut journey,
            ..
        } = picked;
        let written = if handed.is_ok() {
            journey.state = XmipJourneyState::Completed;
            self.pickup.delivered(&released, &journey)
        } else {
            journey.state = XmipJourneyState::Failed;
            self.pickup.kept(&released, &journey)
        };
        if written.is_err() {
            self.pickup.again(&released);
        }
    }

    /// Pause or resume the Subscription called `name`, by `who`.
    ///
    /// # Errors
    /// The runtime's refusal, in its words.
    pub fn act(&self, name: &str, act: Act, who: &str) -> Result<String, Error> {
        self.pickup.act(name, act, who).map_err(Error::told)
    }

    /// Replay the Message `message` from the node's Dead Message Queue, by
    /// `who`: what it opens is held and picked up as a resume's is.
    ///
    /// # Errors
    /// The runtime's refusal, in its words.
    pub fn replay(&self, message: &str, who: &str) -> Result<String, Error> {
        self.pickup.replay(message, who).map_err(Error::told)
    }

    /// Record every Subscription, and the oldest of the Dead Message Queue,
    /// as the node publishes them.
    pub fn round(&self, snapshot: &mut Snapshot) {
        for subscription in self.pickup.standing() {
            snapshot.record_subscription(subscription);
        }
        if let Ok((_, dead)) = self.pickup.dead_messages(runtime::pickup::PUBLISHED) {
            for entry in dead {
                snapshot.record_dead_message(entry);
            }
        }
    }

    /// The pair `released` is and its Journey, read back from the Ledger;
    /// none where it is not a pair, which is passed over. A Failed one is
    /// let go of again only by a resume: the operator's retry.
    fn read_back(&self, released: &Released) -> Result<Option<(Handoff, XmipJourney)>, Error> {
        let id = released.held.hold.journey;
        let record = self.storage.read_journey(id).map_err(Error::of)?;
        let journey = record.and_then(|record| XmipJourney::from_record(&record.body).ok());
        let Some(journey) = journey else {
            self.pickup
                .unreadable(released, "its Journey does not read");
            return Ok(None);
        };
        if journey.messages().is_empty() {
            self.pickup
                .unreadable(released, "its Journey holds no Message");
            return Ok(None);
        }
        let kept = runtime::sequence::Kept::read(&released.held.hold.body);
        let Some(handoff) = kept.ok().and_then(|kept| Handoff::decode(kept.identity)) else {
            self.pickup
                .unreadable(released, "it is not a pair this node held");
            return Ok(None);
        };
        Ok(Some((handoff, journey)))
    }
}

/// The node's own embedded Storage node: `RocksDB` for the Ledger and
/// `SQLite` for the administration and the audit databases, sealed under
/// the machine's key store — DPAPI on Windows, a private file elsewhere.
fn storage(shared: &Path, name: &str) -> Result<Arc<dyn XmipStorage>, Error> {
    let keys = shared.join("keys").join(name);
    let keys = cfg_select! {
        windows => Held::new(secret_dpapi::Dpapi::new(keys)),
        _ => Held::new(secret_file::KeyFile::new(keys)),
    };
    let kek = KekName::new(runtime::storage::KEK).map_err(Error::of)?;
    let directory = shared.join("storage").join(name);
    std::fs::create_dir_all(&directory).map_err(Error::of)?;
    let opened = || -> Result<_, persist::PersistError> {
        let ledger = rocksdb::RocksDb::open(&directory.join("runtime"))?;
        let [_, administration, audit] = runtime::storage::FILES;
        let administration = sqlite::Sqlite::open(&directory.join(administration))?;
        let audit = sqlite::Sqlite::open(&directory.join(audit))?;
        Embedded::open(ledger, administration, audit, &keys, &kek)
    };
    Ok(Arc::new(opened().map_err(Error::of)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::{path, path_roster, scratch, test_cluster};
    use crate::verdict::Contract;
    use audit_file::FileSink;
    use std::assert_matches;

    /// The test cluster's work processing node, which takes up the Subscriptions.
    fn started(shared: &Path, audit: &ProgramAudit) -> Subscribing {
        let cluster = test_cluster();
        let [_, processing, _] = path(&cluster);
        let node = format!("{}/node/{processing}", cluster.scope());
        let roster =
            Roster::parse(&path_roster(&cluster)).expect("the roster should be well formed");
        Subscribing::start(&node, processing, &roster, shared, audit)
            .expect("the Subscriptions should be taken up")
    }

    /// The Applications the shipped configuration holds.
    fn designed() -> Vec<configure::XmipApplication> {
        configure::applications(selected_cluster()).expect("the shipped configuration should read")
    }

    /// The id of the Subscription the round's stream is picked up by, and
    /// the Send Port it routes to, read from the configuration.
    fn routing(round: u64) -> (String, String) {
        let streams = IncomingStreams::shipped().expect("the shipped streams should read");
        let relayed = streams.routable();
        let round = usize::try_from(round).expect("the round should be small");
        let incoming = &relayed[round % relayed.len()];
        let promoted = streams
            .promoted(&incoming.bytes)
            .expect("it should be promoted");
        designed()
            .into_iter()
            .flat_map(|application| application.subscriptions)
            .find(|subscription| subscription.filter.evaluate(&promoted).holds())
            .map(|subscription| (subscription.id, subscription.destination.name().to_string()))
            .expect("every stream should be picked up")
    }

    #[test]
    fn the_shipped_applications_read_and_a_pair_routes_as_its_rounds_stream() {
        for application in designed() {
            assert!(
                application.problems().is_empty(),
                "{:?}",
                application.problems()
            );
        }
        let shipped = IncomingStreams::shipped().expect("the shipped streams should read");
        let routable = shipped.routable().len() as u64;
        assert_eq!(
            routing(1),
            routing(1 + routable),
            "the same stream a turn later"
        );
    }
    fn pair(round: u64) -> Handoff {
        Handoff {
            transport: "tcp".to_string(),
            contract: Contract::Json,
            round,
            from: test_cluster().with_role("receiving").name.clone(),
            bytes: Contract::Json.payload(),
        }
    }

    #[test]
    fn the_configured_subscriptions_route_hold_while_paused_and_survive_a_restart() {
        let shared = scratch("subscribing");
        let audit = ProgramAudit::new(
            "xmip-system-test-subscribing-test",
            Some(FileSink::new(&*shared)),
        );
        let subscribing = started(&shared, &audit);

        let mut snapshot = Snapshot::new();
        subscribing.round(&mut snapshot);
        let names: Vec<String> = snapshot.subscriptions().map(|s| s.name.clone()).collect();
        let mut configured: Vec<String> = designed()
            .iter()
            .flat_map(|application| &application.subscriptions)
            .map(|subscription| subscription.id.clone())
            .collect();
        configured.sort();
        assert_eq!(names, configured, "every Application's, by id");
        // The Subscription the first round's stream is picked up by, two
        // later rounds it picks up too, one another takes, and the Send Port
        // it routes to: read from the configuration.
        let (id, port) = routing(1);
        let same: Vec<u64> = (2..60)
            .filter(|round| routing(*round).0 == id)
            .take(2)
            .collect();
        let other = (2..60)
            .find(|round| routing(*round).0 != id)
            .expect("another Subscription should take a round");
        let structured = snapshot
            .subscriptions()
            .find(|s| s.name == id)
            .expect("the Subscription should be configured");
        assert!(
            structured.file.ends_with(".node.xmip"),
            "{}",
            structured.file
        );
        assert!(
            structured
                .configuration
                .starts_with("[[xmip_applications.subscriptions]]\n")
                && structured.configuration.contains(&format!("id = \"{id}\"")),
            "{}",
            structured.configuration
        );
        assert!(
            structured.configuration.contains(&port)
                && structured.configuration.contains("content:edi:UNH/2/1"),
            "{}",
            structured.configuration
        );

        let routed = |subscribing: &Subscribing, round| {
            let published = subscribing.route(&pair(round));
            published.expect("the pair should be published")
        };
        assert!(routed(&subscribing, 1), "picked up");
        subscribing
            .act(&id, Act::Pause, "alice")
            .expect("the pause should be taken");
        assert!(!routed(&subscribing, same[0]), "held");
        assert!(!routed(&subscribing, same[1]), "held");
        assert!(routed(&subscribing, other), "another Subscription's");
        drop(subscribing);

        let again = started(&shared, &audit);
        let mut snapshot = Snapshot::new();
        again.round(&mut snapshot);
        let held = snapshot
            .subscriptions()
            .find(|s| s.name == id)
            .expect("the Subscription should be configured");
        assert_eq!((held.state, held.held), (observe::PauseState::Paused, 2));

        again
            .act(&id, Act::Resume, "alice")
            .expect("the resume should be taken");
        let released = again.released();
        let rounds: Vec<u64> = released.iter().map(|one| one.handoff.round).collect();
        assert_eq!(rounds, same, "oldest first, nothing lost");
        assert_eq!(released[1].handoff.bytes, Contract::Json.payload());
        // What a held pair published is the round's stream itself: the
        // bytes promoted and routed, never the pair's (`route`).
        let streams = IncomingStreams::shipped().expect("the shipped streams should read");
        let relayed = streams.routable();
        let messages = released[1].journey.messages();
        let message = messages.last().expect("the Journey should hold one");
        let bytes = crate::ledger_stream::read_whole(&again.storage, message.stream_id)
            .expect("its Stream should read back");
        let round = usize::try_from(same[1]).expect("the round should be small");
        assert_eq!(bytes, relayed[round % relayed.len()].bytes);
        assert_eq!(streams.routed(&bytes), [port], "by its own bytes");
        let mut released = released.into_iter();
        let first = released.next().expect("round 2 should be released");
        again.done(first, &Err(Error::refused("the send stage is gone")));
        for one in released {
            again.done(one, &Ok(()));
        }
        let mut snapshot = Snapshot::new();
        again.round(&mut snapshot);
        let held = snapshot
            .subscriptions()
            .find(|s| s.name == id)
            .expect("the Subscription should be configured");
        assert_eq!(held.held, 1, "what was not handed on stays held");
        assert!(again.released().is_empty(), "Failed: not tried by itself");
        assert_matches!(again.act(&id, Act::Remove, "alice"), Err(_));
        drop(again);
    }
}
