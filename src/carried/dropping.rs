//! A stream dropped into a Receive Location: stamped (`stamp.rs`), handed
//! to the sender the firewall's opening names where far ends carry the files — into a
//! folder on this computer, or pushed to a Location listening on its node —
//! or dropped by the rig itself, then recorded with the Send Port its route
//! names and said as a recent item. Split from `carried.rs` on 2026-11-22.
//! And, in a run's first round, every pair the firewall refuses tried, each
//! judged as a health record of its own (ADR-0028, amendment 2026-12-08),
//! and every crossing the proxy settings put through a proxy probed through
//! it, each judged the same way (ADR-0079).

use std::time::Instant;

use observe::{Health, HealthRecord, Item, ItemKind, Snapshot};

use super::spot::{self, located, placed_name};
use super::{Carried, Dropped, Spot, stamp};
use crate::Error;
use crate::external::crossing::Trial;
use crate::incoming::IncomingStream;

impl Carried {
    pub(super) fn drop_round(&mut self, root: &str, now: i64) -> Vec<(usize, String)> {
        let mut failed = Vec::new();
        let mut pending = vec![0usize; self.drops.len()];
        for dropped in self.dropped.values() {
            pending[dropped.location] += 1;
        }
        self.business_round(root, now, &mut pending, &mut failed, false);
        for location in 0..self.drops.len() {
            let streams = std::mem::take(&mut self.drops[location].streams);
            let capacity = self.pending_limit.map_or(self.batch, |limit| {
                self.batch.min(limit.saturating_sub(pending[location]))
            });
            for _ in 0..capacity {
                let place = &mut self.drops[location];
                let at = place.next % streams.len();
                place.next += 1;
                place.ordinary_due = false;
                if let Err(problem) = self.dropping(root, location, &streams[at], now) {
                    failed.push((location, problem.to_string()));
                }
            }
            self.drops[location].streams = streams;
        }
        failed
    }

    /// `stream` dropped into the Location at `location`, recorded with
    /// the Send Port its route names, and said as a recent item.
    pub(super) fn dropping(
        &mut self,
        root: &str,
        location: usize,
        incoming: &IncomingStream,
        now: i64,
    ) -> Result<(), Error> {
        let ports = self.streams.routed(&incoming.bytes);
        self.offer(root, location, incoming, ports, now)
    }

    pub(super) fn offer(
        &mut self,
        root: &str,
        location: usize,
        incoming: &IncomingStream,
        ports: Vec<String>,
        now: i64,
    ) -> Result<(), Error> {
        let name = format!("{}-{}.edi", incoming.stem, self.next);
        let stamp = stamp::of(&self.run, self.next);
        self.next += 1;
        let binding = &self.drops[location].binding;
        let into =
            |error: Error| Error::failed(format!("{name} into {}", binding.placement.name), error);
        let bytes = stamp::stamped(&incoming.bytes, &stamp).map_err(into)?;
        // Who dropped it and when: a far end says both, the moment it
        // renamed the file in; the rig's own drop is now.
        let mut by: Option<(String, Instant)> = None;
        let written = match (&binding.spot, self.far.as_mut()) {
            (Spot::Folder(folder), Some(far)) => far
                .dropped(
                    &binding.placement,
                    &bytes,
                    (&folder.to_string_lossy(), &name),
                )
                .map(|(sender, at)| by = Some((sender.to_string(), at))),
            (Spot::Listening(address), Some(far)) => far
                .dropped(&binding.placement, &bytes, (address, &name))
                .map(|(sender, at)| by = Some((sender.to_string(), at))),
            (Spot::Listening(address), None) => Err(Error::refused(format!(
                "{address} listens for the far ends' push, and none is running"
            ))),
            (Spot::Folder(folder), None) => spot::put(folder, &name, &bytes).map_err(Error::of),
        };
        written.map_err(into)?;
        let to = if ports.is_empty() {
            "no Subscription".to_owned()
        } else {
            ports
                .iter()
                .map(|port| self.at(port).map_or_else(|| port.clone(), placed_name))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let from = placed_name(&binding.placement);
        self.activity.record(Item {
            kind: ItemKind::Stream,
            scope: located(root, &binding.placement),
            id: name.clone(),
            bytes: bytes.len() as u64,
            detail: by.as_ref().map_or_else(
                || format!("from {from} → to {to}"),
                |(sender, _)| format!("from {from} → to {to}, sent by {sender}"),
            ),
            observed_unix_nanos: now,
        });
        if ports.is_empty() {
            self.dead.expect(&name, &binding.placement.name);
        }
        let place = self.drops[location].queue.joined();
        for port in &ports {
            *self.expected_ports.entry(port.clone()).or_default() += 1;
        }
        self.dropped.insert(
            stamp,
            Dropped {
                name,
                location,
                at: by.map_or_else(Instant::now, |(_, at)| at),
                ports,
                bytes,
                place,
            },
        );
        Ok(())
    }
}

impl Carried {
    /// Every pair the firewall refuses tried once, inbound by a sender and
    /// outbound by a receiver, each judged under `<root>/firewall/<from>/<to>`:
    /// Fine where refused, as the firewall declares, and Done where let
    /// through or never answered.
    pub(super) fn refusals(&mut self, root: &str, snapshot: &mut Snapshot, now: i64) {
        let Some(far) = self.far.as_mut() else {
            return;
        };
        let bindings: Vec<&super::Binding> = self.drops.iter().map(|one| &one.binding).collect();
        let mut trials: Vec<Trial> = far
            .refused_inbound(&bindings)
            .into_iter()
            .map(|(sender, binding)| far.tried(&sender, binding))
            .collect();
        trials.extend(far.refused_outbound());
        for trial in trials {
            let (health, evidence) = match &trial.refused {
                Ok(words) => (
                    Health::Fine,
                    format!(
                        "{} tried {} on {}, refused as the firewall declares: {words}",
                        trial.from, trial.location, trial.to
                    ),
                ),
                Err(problem) => (Health::Done, problem.clone()),
            };
            snapshot.record_health(HealthRecord {
                scope: format!("{root}/firewall/{}/{}", trial.from, trial.to),
                health,
                severity: if health == Health::Fine { 0 } else { 60 },
                evidence,
                observed_unix_nanos: now,
            });
        }
    }

    /// Every crossing the proxy settings put through a proxy, probed
    /// through it as it runs as a far end of its own, each judged under
    /// `<root>/proxy/<node>/<far end>`: Fine where the probe met what the
    /// settings say, a tunnel opened or a blocked one refused, and Done
    /// where it did not; one Done record where the crossings did not read.
    pub(super) fn proxied(&self, root: &str, snapshot: &mut Snapshot, now: i64) {
        let Some(far) = self.far.as_ref() else {
            return;
        };
        let probes = match far.proxied() {
            Ok(probes) => probes,
            Err(problem) => {
                snapshot.record_health(HealthRecord {
                    scope: format!("{root}/proxy"),
                    health: Health::Done,
                    severity: 60,
                    evidence: problem.to_string(),
                    observed_unix_nanos: now,
                });
                return;
            }
        };
        for probe in probes {
            let health = if probe.as_said {
                Health::Fine
            } else {
                Health::Done
            };
            let evidence = format!(
                "{} reaches {} through {}, {} as the proxy settings say: {}; {}",
                probe.node,
                probe.peer,
                probe.proxy,
                probe.verdict,
                probe.probed.words(),
                probe.probed.why()
            );
            snapshot.record_health(HealthRecord {
                scope: format!("{root}/proxy/{}/{}", probe.node, probe.peer),
                health,
                severity: if probe.as_said { 0 } else { 60 },
                evidence,
                observed_unix_nanos: now,
            });
        }
    }
}
