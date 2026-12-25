//! Compare the actual consuming nodes with the cluster drawing after delivery.
use std::collections::BTreeMap;
use std::time::Instant;

use observe::topology::{Relation, draw};
use runtime::plane::gather::{Gathered, Gatherer, Said};
use xmip_core_test_system_test::carried::LOST;

pub(super) fn check(watch: &Gatherer) -> Result<(), String> {
    let deadline = Instant::now() + LOST;
    let mut view = watch.gathered();
    loop {
        let Err(problem) = verify(&view) else {
            return Ok(());
        };
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(problem);
        }
        view = watch.wait(view.revision, left);
    }
}

#[expect(
    clippy::print_stdout,
    reason = "report the verified pairs with the live receipts"
)]
fn verify(view: &Gathered) -> Result<(), String> {
    if view.heard.is_empty() {
        return Err("waiting for membership".into());
    }
    let mut received = BTreeMap::<&str, u64>::new();
    let mut pairs = 0;
    let mut journeys = 0_u64;
    let mut bytes = 0_u64;
    for member in &view.heard {
        let Said::Published {
            drawing: Some(drawing),
            ..
        } = &member.said
        else {
            return Err(format!("waiting for {}", member.node));
        };
        let counts = drawing
            .handovers
            .as_ref()
            .ok_or_else(|| format!("no handover counters from {}", member.node))?;
        let to = draw::node_id(&member.node);
        for (publisher, &(count, size)) in counts {
            let from = draw::node_id(publisher);
            let found = view.topology.links.iter().find(|one| {
                one.relation == Relation::HandsWorkTo && one.from == from && one.to == to
            });
            let Some(link) = found else {
                return Err(format!(
                    "missing configured link {from} -> {to} for {count}"
                ));
            };
            if from == to
                || !link.traffic.journeys
                || link.volume != count
                || link.traffic.payload_bytes != Some(size)
            {
                return Err(format!(
                    "expected {count} Journeys and {size} bytes on {link:?}"
                ));
            }
            *received.entry(publisher).or_default() += count;
            pairs += 1;
            journeys += count;
            bytes += size;
        }
    }
    reconcile(view, &received)?;
    if journeys > 0 && bytes == 0 {
        return Err("business handovers without measured payload".into());
    }
    println!("Topology validated {pairs} active pairs, {journeys} Journeys, {bytes} bytes");
    Ok(())
}

/// Check against independent publisher totals after the two delivery rounds.
/// A publisher eligible to consume its own Journey may have kept it locally.
fn reconcile(view: &Gathered, received: &BTreeMap<&str, u64>) -> Result<(), String> {
    let mut expected = BTreeMap::<&str, (u64, u64)>::new();
    for route in view.snapshot.subscriptions().filter(|s| s.picked_up > 0) {
        let publisher = draw::label(&route.node);
        let (least, most) = expected.entry(publisher).or_default();
        let Some(nodes) = &route.destination_nodes else {
            return Err(format!("missing placements for {}", route.name));
        };
        if !nodes.is_empty() && !nodes.iter().any(|name| name == publisher) {
            *least += route.picked_up;
        }
        if nodes.iter().any(|name| name != publisher) {
            *most += route.picked_up;
        }
    }
    if expected.is_empty() {
        return Err("waiting for routed Messages".into());
    }
    for source in received.keys() {
        if !expected.contains_key(source) {
            return Err(format!("no matching publication from {source}"));
        }
    }
    for (source, (least, most)) in expected {
        let count = received.get(source).copied().unwrap_or_default();
        if !(least..=most).contains(&count) {
            return Err(format!(
                "{source} published {least}..={most} remote Journeys, got {count}"
            ));
        }
    }
    Ok(())
}
