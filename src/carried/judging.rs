//! Judging what arrived: each file the Send Ports delivered since the last
//! judgment, paired with its drop by the stamp it carries, judged once and
//! let go of, and how long the rest have waited. Split from `carried.rs` on
//! 2026-11-22, when the far ends outside the cluster came to carry the
//! files (ADR-0028, amendment 2026-11-22).

use std::collections::BTreeSet;
use std::time::Instant;

use observe::{Item, ItemKind};
use xcore::lock::Locked;

use super::spot::{placed_name, port_located, taken};
use super::{Came, Carried, LOST, stamp};

impl Carried {
    /// Release any Send Port strike, then drain the run. A timeout ends
    /// verification with outstanding evidence, never a successful delivery.
    /// Read the selected cluster's DMQ publications only while needed.
    pub fn settle(&mut self, root: &str, mut latest: impl FnMut() -> observe::Snapshot) {
        self.send_strike.lift();
        let started = Instant::now();
        let budget = super::drain::budget(self.judged.slowest());
        let ran = started.duration_since(self.began);
        let total = super::drain::total(budget, self.left(), (self.judged.tally().0, ran));
        let mut drain = super::drain::Drain::new(started, self.progress(), (budget, total));
        println!(
            "Delivery drain started (idle budget {budget:?}, {total:?} in all): {}",
            self.words()
        );
        let mut reported = false;
        loop {
            let now = observe::now_unix_nanos();
            self.judge(root, now);
            let mut failed = Vec::new();
            self.business_round(root, now, &mut vec![0; self.drops.len()], &mut failed, true);
            if !failed.is_empty() {
                eprintln!("Business traffic failed {failed:?}");
                return;
            }
            if self.dead.missing() {
                self.dead.observe(&latest());
            }
            if !self.dead.missing() && self.dropped.values().all(|drop| drop.ports.is_empty()) {
                return;
            }
            if !reported && started.elapsed() >= LOST {
                println!("Still draining after {LOST:?}: {}", self.words());
                reported = true;
            }
            let Some(left) = drain.remaining(Instant::now(), self.progress()) else {
                let left = self.left();
                if drain.overran(Instant::now()) {
                    eprintln!(
                        "Delivery drain passed its {total:?} with {left} left: {}",
                        self.words()
                    );
                } else {
                    eprintln!("Delivery drain stalled for {budget:?}: {}", self.words());
                }
                return;
            };
            // DMQ snapshots have no receiver notification.
            let wait = if self.dead.missing() {
                left.min(budget / 600)
            } else {
                left
            };
            self.arrived.wait(wait);
        }
    }

    /// What the drain still waits for: deliveries owed, and unmatched files
    /// whose DMQ record is not seen.
    fn left(&self) -> usize {
        let owed: usize = self.dropped.values().map(|drop| drop.ports.len()).sum();
        owed + self.dead.left()
    }

    fn progress(&self) -> (u64, usize) {
        (self.judged.tally().0, self.dead.confirmed())
    }

    /// Check the final destination and content of every routed test file.
    ///
    /// # Errors
    /// A routed file is outstanding, damaged or delivered to another port,
    /// or an unmatched file lacks its own DMQ record.
    pub fn verify_delivery(&self) -> Result<(), crate::Error> {
        if let Some(duplicate) = &self.duplicate {
            return Err(crate::Error::refused(duplicate.clone()));
        }
        self.verify_business()?;
        let (whole, arrived) = self.judged.tally();
        let pending = self
            .dropped
            .values()
            .map(|drop| drop.ports.len())
            .sum::<usize>();
        if whole == arrived && pending == 0 && !self.dead.missing() {
            return Ok(());
        }
        let wrong = arrived - whole;
        let examples = self
            .dropped
            .values()
            .flat_map(|drop| {
                drop.ports
                    .iter()
                    .map(|port| format!("{} to {port}", drop.name))
            })
            .take(3)
            .collect::<Vec<_>>()
            .join(", ");
        Err(crate::Error::refused(format!(
            "{pending} pending [{examples}], {wrong} damaged or misdirected, {whole} delivered whole, {}",
            self.dead.words()
        )))
    }

    /// How many files arrived whole where they were sent.
    #[must_use]
    pub fn arrived(&self) -> u64 {
        self.judged.tally().0
    }

    /// What the spots told of since this was last asked, each file taken
    /// off its Send Port's spot, as its Party takes what it is delivered,
    /// and kept by the stamp its bytes carry where this run dropped one so
    /// stamped: a file is paired with its drop by what it says, whatever it
    /// is called where it arrived. One that carries no stamp of this run's
    /// is let go of as it is seen.
    pub(super) fn resolve(&mut self) {
        // Taken whole, the record let go of at once: the spots go on telling.
        let told = std::mem::take(&mut *self.arrived.files.locked());
        for ((name, port), seen) in told {
            let Some(placed) = self.ports.get(&port) else {
                continue;
            };
            let Some(bytes) = taken(&placed.spot, &name) else {
                continue;
            };
            let Some(stamp) = stamp::read(&bytes) else {
                continue;
            };
            if self.dropped.contains_key(&stamp) {
                self.came.push((stamp, Came { port, seen, bytes }));
            } else if stamp.strip_prefix(&self.run).is_some_and(|suffix| {
                suffix.len() == 10 && suffix.parse::<u64>().is_ok_and(|id| id < self.next)
            }) && self.duplicate.is_none()
            {
                // A completed stamp from this run returning after its receipt
                // was retired. Keep one example, never a growing set of IDs.
                self.duplicate = Some(format!("Unexpected repeat of {stamp} at {port} as {name}"));
            }
        }
    }

    /// Every file that arrived since the last judgment, judged once and
    /// let go of: whole where its route sends it, elsewhere, or with other
    /// bytes; each arrival said as a recent item. What has not arrived is
    /// how long it has waited since its turn came. Nothing it keeps grows
    /// with the run's age: an arrival is let go of once judged, one of no file
    /// this run dropped as it is seen, and a stream no Subscription takes once
    /// it is older than [`LOST`].
    pub(super) fn judge(&mut self, root: &str, now: i64) {
        self.resolve();
        let came = std::mem::take(&mut self.came);
        let mut judged = Vec::new();
        for (stamp, Came { port, seen, bytes }) in came {
            let (Some(dropped), Some(placed)) =
                (self.dropped.get_mut(&stamp), self.ports.get(&port))
            else {
                continue;
            };
            let name = &dropped.name;
            let whole = bytes == dropped.bytes;
            let took = seen.saturating_duration_since(dropped.at);
            let expected = dropped.ports.iter().position(|target| target == &port);
            let destination = expected.map(|index| dropped.ports.remove(index));
            let routed = (
                destination
                    .as_ref()
                    .or_else(|| dropped.ports.first())
                    .map(String::as_str),
                port.as_str(),
            );
            self.judged
                .arrived(name, dropped.location, routed, (whole, took));
            let said = format!(
                "from {} → to {}",
                placed_name(&self.drops[dropped.location].binding.placement),
                placed_name(&placed.placement)
            );
            let detail = match self.far.as_ref().and_then(|far| far.receiver_of(&port)) {
                Some(receiver) => format!("{said}, received by {receiver}"),
                None => said,
            };
            self.activity.record(Item {
                kind: ItemKind::Message,
                scope: port_located(root, &placed.placement),
                id: name.clone(),
                bytes: dropped.bytes.len() as u64,
                detail,
                observed_unix_nanos: now,
            });
            if dropped.ports.is_empty() && whole && destination.is_some() {
                for case in &mut self.cases {
                    case.received(&stamp);
                }
            }
            self.drops[dropped.location]
                .queue
                .arrived(seen, dropped.ports.is_empty());
            if dropped.ports.is_empty() {
                judged.push(stamp);
            }
        }
        for stamp in judged {
            self.dropped.remove(&stamp);
        }
        let at = Instant::now();
        self.dropped
            .retain(|_, dropped| !dropped.ports.is_empty() || at.duration_since(dropped.at) < LOST);
        self.queued(at);
        // A file the Send Port strike holds waits from its backoff after the
        // strike, and is said held until then (`struck.rs`); so do those that
        // may stand behind it, in a Location that has one for that Send Port.
        let held = self.held.as_ref();
        let drops = &self.drops;
        let behind: BTreeSet<usize> = self
            .dropped
            .values()
            .filter(|one| held.is_some_and(|strike| one.ports.contains(&strike.port)))
            .map(|one| one.location)
            .collect();
        let behind = &behind;
        let waiting = self.dropped.values().flat_map(|dropped| {
            dropped.ports.iter().map(move |port| {
                let holding = held.filter(|strike| strike.holds(port, dropped.at));
                let came = dropped
                    .place
                    .turn(&drops[dropped.location].queue, dropped.at);
                let from = held
                    .filter(|_| behind.contains(&dropped.location))
                    .map_or(came, |strike| strike.until.max(came));
                let kept = holding.filter(|strike| at < strike.until);
                (
                    dropped.name.as_str(),
                    dropped.location,
                    at.saturating_duration_since(from),
                    kept.map(|strike| strike.port.as_str()),
                )
            })
        });
        self.judged.waiting(waiting);
    }

    /// Each Location's streams still waiting counted, and each of them that
    /// was passed over found so, at `at`.
    fn queued(&mut self, at: Instant) {
        let mut waiting = vec![0; self.drops.len()];
        for dropped in self.dropped.values().filter(|one| !one.ports.is_empty()) {
            waiting[dropped.location] += 1;
        }
        for (place, waiting) in self.drops.iter_mut().zip(waiting) {
            place.queue.holds(waiting);
        }
        for dropped in self.dropped.values_mut() {
            dropped.place.look(&self.drops[dropped.location].queue, at);
        }
    }
}

impl Carried {
    /// Expected deliveries by configured Send Port, including idle ports.
    pub fn expected_ports(&self) -> impl Iterator<Item = (&str, u64)> {
        self.ports.keys().map(|name| {
            (
                name.as_str(),
                self.expected_ports.get(name).copied().unwrap_or_default(),
            )
        })
    }

    /// Check the receivers after the last sender stops. Two arrivals with
    /// the same name can otherwise share one entry in the notification map.
    ///
    /// # Errors
    /// No receivers attached, or their total differs from the routed count.
    pub fn verify_receipts(&mut self, root: &str) -> Result<(), crate::Error> {
        self.judge(root, observe::now_unix_nanos());
        self.verify_delivery()?;
        let far = self
            .far
            .as_ref()
            .ok_or_else(|| crate::Error::refused("no receivers"))?;
        let received = far.received();
        let expected: u64 = self.expected_ports().map(|(_, count)| count).sum();
        if received != expected {
            return Err(crate::Error::refused(format!(
                "expected {expected} external receipts, observed {received}"
            )));
        }
        Ok(())
    }

    /// The judgment so far, in words.
    #[must_use]
    pub fn words(&self) -> String {
        let (delivered, routed) = self.judged.tally();
        let waiting = self
            .dropped
            .values()
            .map(|dropped| dropped.ports.len())
            .sum::<usize>();
        let carried = format!(
            "{delivered} of {} carried",
            routed + u64::try_from(waiting).unwrap_or(0)
        );
        let cases: u64 = self.business_receipts().map(|(_, count)| count).sum();
        let carried = format!("{carried}, {cases} business cases, {}", self.dead.words());
        match &self.far {
            Some(far) => format!("{carried}; {}", far.words()),
            None => carried,
        }
    }
}
