//! The streams the Parties and the company's ERP trade, as real trading
//! Parties send them (the owner, 2026-11-10: *Do your [System Tests] test,
//! promotion thing*; ADR-0028, amendment 2026-11-11): UN/EDIFACT
//! interchanges of the latest published directory, D.24A — orders, order
//! responses, dispatch advices, invoices, remittance advices, receiving
//! advices, inventory reports, price catalogues and multiple payment
//! orders — written by hand, each Party's own ids in its interchange header
//! and the company's `SYSTEM-TEST`.
//!
//! They are data, not code: `stream/<Location>/` holds each Receive
//! Location's own, the folder named as `configure::placed::Placement::folded`
//! names it, and `stream/unrouted/` a real stream no Subscription
//! takes, which the 50-second fault drops. A placed Receive Location with no
//! streams is REFUSED as the run starts, naming it.
//!
//! **The route is the product's.** Which Send Port a stream goes to is
//! what the cluster's Subscriptions say of the properties promoted from it,
//! read as a node reads them: the `content` route technology over the `edi`
//! path language, gathered by `route::Gathering` and decided by
//! `route::publish`. Nothing here routes again. A stream a Subscription
//! hands to a Work Process is followed through it by what its design
//! assigns, applied as a node applies it (`assign::apply`), and routed again
//! the same way (`crate::order_approval`).

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use assign::Assignment;
use context::Context;
use message::{XmipMessage, XmipMessageSection, XmipMessageTreatment};
use route::{Gathering, Promoted, Subscriber, Subscription, publish};
use route_content::ContentSource;
use stream::XmipStream;
use xcore::{SectionId, XmipMessageId, XmipStreamId};

use crate::Error;
use crate::reference_environment::source as selected_cluster;

/// The folder of a stream no Subscription takes.
pub const UNROUTED: &str = "unrouted";

/// One stream: what its file is called, less `.edi`, and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncomingStream {
    pub stem: String,
    pub bytes: Vec<u8>,
}

/// The shipped streams, by folder, and the cluster's Subscriptions with
/// what they read of a stream.
pub struct IncomingStreams {
    by_folder: BTreeMap<String, Vec<IncomingStream>>,
    subscriptions: Vec<Subscription>,
    groups: BTreeMap<String, Vec<String>>,
    /// Each Work Process the rig follows a stream through, by name, with
    /// what it assigns before it publishes (`crate::order_approval`).
    processes: Vec<(String, Vec<Assignment>)>,
    gathering: Gathering,
}

impl fmt::Debug for IncomingStreams {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IncomingStreams")
            .field("folders", &self.by_folder.keys())
            .field("subscriptions", &self.subscriptions)
            .field("processes", &self.processes)
            .finish_non_exhaustive()
    }
}

/// Where the streams are shipped: beside this crate's sources.
#[must_use]
pub fn shipped_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("stream")
}

impl IncomingStreams {
    /// The streams shipped with the System Tests, and the Subscriptions of
    /// its cluster file.
    ///
    /// # Errors
    ///
    /// REFUSED, in words, where the folder or a stream does not read, or
    /// the cluster file's Applications do not.
    pub fn shipped() -> Result<Self, Error> {
        Self::read(&shipped_folder(), selected_cluster())
    }

    /// The streams in `folder`, routed by the Subscriptions of `cluster`.
    ///
    /// # Errors
    ///
    /// As [`IncomingStreams::shipped`].
    pub fn read(folder: &Path, cluster: &str) -> Result<Self, Error> {
        let refused = |what: &Path, error: std::io::Error| {
            Error::failed(
                format!("REFUSED: the System Tests' streams, {}", what.display()),
                error,
            )
        };
        let applications = configure::applications(cluster).map_err(Error::told)?;
        let locations: std::collections::BTreeSet<_> = applications
            .iter()
            .flat_map(|app| &app.receive_locations)
            .map(|location| configure::placed::far_ends::folded(&location.name))
            .collect();
        let mut by_folder: BTreeMap<String, Vec<IncomingStream>> = BTreeMap::new();
        for entry in std::fs::read_dir(folder).map_err(|error| refused(folder, error))? {
            let place = entry.map_err(|error| refused(folder, error))?.path();
            let name = place
                .file_name()
                .map_or_default(|stem| stem.to_string_lossy().into_owned());
            if !place.is_dir() || (name != UNROUTED && !locations.contains(&name)) {
                continue;
            }
            let mut streams = Vec::new();
            for file in std::fs::read_dir(&place).map_err(|error| refused(&place, error))? {
                let file = file.map_err(|error| refused(&place, error))?.path();
                if file.extension().is_none_or(|extension| extension != "edi") {
                    continue;
                }
                let bytes = std::fs::read(&file).map_err(|error| refused(&file, error))?;
                let stem = file
                    .file_stem()
                    .map_or_default(|stem| stem.to_string_lossy().into_owned());
                streams.push(IncomingStream { stem, bytes });
            }
            streams.sort_by(|a, b| a.stem.cmp(&b.stem));
            by_folder.insert(name, streams);
        }
        // What each Work Process whose unit is the System Tests' own assigns
        // before it publishes, so a stream is followed through it.
        let assigned = crate::order_approval::assignments()?;
        let processes: Vec<(String, Vec<Assignment>)> = applications
            .iter()
            .flat_map(|application| application.work_processes.iter())
            .filter(|process| {
                process.module.as_deref() == Some(crate::order_approval::ORIGIN.module)
            })
            .map(|process| (process.name.clone(), assigned.clone()))
            .collect();
        let groups = applications
            .iter()
            .flat_map(|app| &app.send_port_groups)
            .map(|group| (group.name.clone(), group.send_ports.clone()))
            .collect();
        let subscriptions: Vec<Subscription> = applications
            .into_iter()
            .flat_map(|application| application.subscriptions)
            .collect();
        let source = content();
        let sources: [&dyn route::Source; 1] = [&source];
        let gathering = Gathering::of(&sources, &subscriptions);
        if let Some(refused) = gathering.refusals().next() {
            return Err(Error::refused(format!(
                "REFUSED: a Subscription's filter cannot be read: {refused}"
            )));
        }
        Ok(Self {
            by_folder,
            subscriptions,
            groups,
            processes,
            gathering,
        })
    }

    /// The streams of the Receive Location whose folded name is `folded`.
    ///
    /// # Errors
    ///
    /// REFUSED, naming it, where it has none.
    pub fn of(&self, location: &str, folded: &str) -> Result<&[IncomingStream], Error> {
        self.by_folder
            .get(folded)
            .filter(|streams| !streams.is_empty())
            .map(Vec::as_slice)
            .ok_or_else(|| {
                Error::refused(format!(
                    "REFUSED: the Receive Location '{location}' has no streams to send; \
                     put them in streams/{folded}"
                ))
            })
    }

    /// Every Location's streams, folder by folder, the unrouted left out:
    /// what a simulated relay routes its pairs as.
    #[must_use]
    pub fn routable(&self) -> Vec<IncomingStream> {
        self.by_folder
            .iter()
            .filter(|(folder, _)| folder.as_str() != UNROUTED)
            .flat_map(|(_, streams)| streams.iter().cloned())
            .collect()
    }

    /// The streams no Subscription takes, which a strike drops.
    #[must_use]
    pub fn unrouted(&self) -> &[IncomingStream] {
        self.by_folder.get(UNROUTED).map_or(&[], Vec::as_slice)
    }

    /// What the Subscriptions read of `bytes`, promoted as a node promotes
    /// it.
    ///
    /// # Errors
    ///
    /// The source's refusal, where the stream does not read.
    pub fn promoted(&self, bytes: &[u8]) -> Result<Promoted, Error> {
        self.promoted_in(bytes, Context::new())
    }

    /// What the Subscriptions read of `bytes` in a Message whose context is
    /// `context`, promoted as a node promotes it.
    ///
    /// # Errors
    ///
    /// As [`IncomingStreams::promoted`].
    pub fn promoted_in(&self, bytes: &[u8], context: Context) -> Result<Promoted, Error> {
        self.gathering
            .promote(&received(bytes, context))
            .map_err(Error::of)
    }

    /// The Message the Work Processes publish of `bytes` before a Send Port
    /// takes it, as its context ([`IncomingStreams::processed`]) and what the
    /// Subscriptions read of it: what a node that runs no Work Process step
    /// of its own, as the System Tests' simulated node, publishes in its place
    /// (`crate::subscribing`).
    ///
    /// # Errors
    ///
    /// As [`IncomingStreams::promoted`].
    pub fn published(&self, bytes: &[u8]) -> Result<(Context, Promoted), Error> {
        let context = self.processed(bytes);
        let promoted = self.promoted_in(bytes, context.clone())?;
        Ok((context, promoted))
    }

    /// The context of the Message the Work Processes publish of `bytes` before
    /// a Send Port takes it: at each step the first Subscription that takes
    /// it, and where that one hands it to a Work Process the rig follows,
    /// what its design assigns. Empty where none does.
    #[must_use]
    pub fn processed(&self, bytes: &[u8]) -> Context {
        let mut context = Context::new();
        let mut depth = 0;
        while let Ok(promoted) = self.promoted_in(bytes, context.clone()) {
            let routing = publish(&promoted, &self.subscriptions);
            let first = routing.matches.first();
            let Some(Subscriber::WorkProcess(name)) = first.map(|one| &one.destination) else {
                break;
            };
            let Some((_, assigned)) = self.processes.iter().find(|(process, _)| process == name)
            else {
                break;
            };
            depth += 1;
            if !journey::ChainLimit::DEFAULT.permits(depth) {
                break;
            }
            context = assign::apply(context, assigned);
        }
        context
    }

    fn destinations<'a>(&'a self, destination: &'a Subscriber) -> &'a [String] {
        match destination {
            Subscriber::WorkProcess(_) => &[],
            Subscriber::SendPort(port) => std::slice::from_ref(port),
            Subscriber::SendGroup(name) => self
                .groups
                .get(name)
                .map_or_else(|| std::slice::from_ref(name), Vec::as_slice),
        }
    }

    /// The destinations the cluster's Subscriptions route `bytes` to, each
    /// a Send Port's name, in the Subscriptions' order: none for a stream
    /// no Subscription takes. A stream a Subscription hands to a Work
    /// Process is followed through it: the Message it publishes, carrying
    /// what it assigned, is routed again as the node routes it
    /// (`runtime::work_step::acts`), so its destinations are where that
    /// Message goes.
    #[must_use]
    pub fn routed(&self, bytes: &[u8]) -> Vec<String> {
        let Ok((_, promoted)) = self.published(bytes) else {
            return Vec::new();
        };
        self.targets(&promoted)
    }

    pub(crate) fn business_ports(
        &self,
        bytes: &[u8],
        process: &str,
        expected: &str,
    ) -> Result<Vec<String>, Error> {
        let input = self.promoted(bytes)?;
        let routes = publish(&input, &self.subscriptions);
        if routes.destinations() != [&Subscriber::WorkProcess(process.to_owned())] {
            return Err(Error::refused(format!("Expected one route to {process}")));
        }
        let answer = Context::new().with_value(
            "Decision",
            xcore::ScalarValue::Text(xcore::Word::given(expected)),
        );
        let ports = self.targets(&self.promoted_in(bytes, answer)?);
        if ports.is_empty() {
            return Err(Error::refused(format!(
                "{process} has no route for {expected}"
            )));
        }
        Ok(ports)
    }

    fn targets(&self, promoted: &Promoted) -> Vec<String> {
        publish(promoted, &self.subscriptions)
            .matches
            .iter()
            .flat_map(|matched| self.destinations(&matched.destination))
            .cloned()
            .collect()
    }
}

/// The `content` route technology over the path languages linked: what a
/// node built from the personal-computer site reads a filter with, made as
/// xmip-service makes it.
#[must_use]
pub fn content() -> ContentSource {
    ContentSource::over(standard_units::paths::languages())
}

/// `bytes` as a Message received whole, its one section the stream, its
/// context `context`.
fn received(bytes: &[u8], context: Context) -> XmipMessage {
    let section = XmipMessageSection::new(
        SectionId::new(1),
        None,
        XmipStream::new(XmipStreamId::new(1), bytes.to_vec(), None),
        None,
    );
    XmipMessage::received(
        XmipMessageId::new(1),
        vec![section],
        context,
        XmipMessageTreatment::default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_location_exercises_its_configured_destinations() {
        for entry in std::fs::read_dir(shipped_folder().with_file_name("configuration"))
            .expect("configurations")
        {
            let path = entry.expect("file").path();
            if path.extension().is_some_and(|ext| ext == "xmip") {
                check_routes(&std::fs::read_to_string(path).expect("configuration"));
            }
        }
    }

    fn check_routes(source: &str) {
        let streams =
            IncomingStreams::read(&shipped_folder(), source).expect("the shipped streams read");
        let applications = configure::applications(source).expect("the cluster reads");
        let ports: Vec<&str> = applications
            .iter()
            .flat_map(|application| &application.send_ports)
            .map(|port| port.name.as_str())
            .collect();
        let mut locations = 0;
        let mut exercised = std::collections::BTreeSet::new();
        for application in &applications {
            for location in &application.receive_locations {
                let folded = configure::placed::Placement {
                    placed: configure::placed::Placed::Receive,
                    application: application.name.clone(),
                    name: location.name.clone(),
                    node: String::new(),
                    port: None,
                }
                .folded();
                let own = streams.of(&location.name, &folded).expect("its streams");
                for incoming in own {
                    let routed = streams.routed(&incoming.bytes);
                    assert!(!routed.is_empty(), "{}: no route", incoming.stem);
                    for port in &routed {
                        assert!(ports.contains(&port.as_str()), "{routed:?}");
                    }
                    exercised.extend(routed);
                }
                locations += 1;
            }
        }
        assert!(locations > 0);
        let missing: Vec<&str> = ports
            .into_iter()
            .filter(|port| !exercised.contains(*port))
            .collect();
        assert!(
            missing.is_empty(),
            "configured Send Ports lack periodic input: {missing:?}"
        );
    }

    #[test]
    fn a_group_requires_delivery_to_every_member() {
        let mut streams = IncomingStreams::shipped().expect("read");
        streams
            .groups
            .insert("Both".into(), vec!["Out".into(), "Archive".into()]);
        let group = Subscriber::SendGroup("Both".into());
        assert_eq!(streams.destinations(&group), ["Out", "Archive"]);
    }

    #[test]
    fn a_stream_is_routed_by_its_message_type_and_its_recipient() {
        let streams = IncomingStreams::shipped().expect("read");
        let order = &streams
            .of("Sales orders from Party-A", "sales-orders-from-party-a")
            .expect("streams")[0];
        let promoted = streams.promoted(&order.bytes).expect("promoted");
        assert_eq!(promoted.get("message.edi(\"UNH/2/1\")"), Some("ORDERS"));
        assert_eq!(
            promoted.get("message.edi(\"UNB/3/1\")"),
            Some("SYSTEM-TEST")
        );
        assert_eq!(streams.routed(&order.bytes), ["Sales orders to ERP"]);
    }

    #[test]
    fn the_unrouted_stream_is_taken_by_no_subscription_and_a_location_with_none_is_refused() {
        let streams = IncomingStreams::shipped().expect("read");
        let first = streams.unrouted().first();
        assert!(first.is_some(), "a stream no Subscription takes is shipped");
        for incoming in streams.unrouted() {
            assert_eq!(streams.routed(&incoming.bytes), Vec::<String>::new());
        }
        let refused = streams
            .of("Nowhere", "nowhere")
            .expect_err("none")
            .to_string();
        assert!(
            refused.starts_with("REFUSED") && refused.contains("Nowhere"),
            "{refused}"
        );
    }

    /// A sales order is handed to the Work Process "Order approval" alone,
    /// and the Message it publishes, marked approved, to the ERP's Send
    /// Port: the route the judge expects it at.
    #[test]
    fn a_sales_order_is_approved_by_the_work_process_before_the_erp_takes_it() {
        let streams = IncomingStreams::shipped().expect("read");
        let order = &streams
            .of("Sales orders from Party-C", "sales-orders-from-party-c")
            .expect("streams")[0];
        let promoted = streams.promoted(&order.bytes).expect("promoted");
        let first: Vec<Subscriber> = publish(&promoted, &streams.subscriptions)
            .matches
            .into_iter()
            .map(|matched| matched.destination)
            .collect();
        assert_eq!(
            first,
            [Subscriber::WorkProcess("Order approval".to_string())]
        );
        let published = streams.processed(&order.bytes);
        assert_eq!(
            published.get("Approval"),
            Some(&xcore::ScalarValue::Text("approved".into()))
        );
        assert_eq!(streams.routed(&order.bytes), ["Sales orders to ERP"]);
        // Every other stream goes where it went: no Work Process takes it.
        let remittance = &streams
            .of(
                "Remittance advices from Party-E",
                "remittance-advices-from-party-e",
            )
            .expect("streams")[0];
        assert!(
            streams
                .processed(&remittance.bytes)
                .get("Approval")
                .is_none()
        );
        assert_eq!(
            streams.routed(&remittance.bytes),
            ["Remittance advices to ERP"]
        );
    }
}
