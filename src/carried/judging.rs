//! Judging what arrived: each file the Send Ports delivered since the last
//! judgment, paired with its drop by the stamp it carries, judged once and
//! let go of, and how long the rest have waited. Split from `carried.rs` on
//! 2026-11-22, when the far ends outside the cluster came to carry the
//! files (ADR-0028, amendment 2026-11-22).

use std::time::{Duration, Instant};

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
        let deadline = Instant::now() + LOST;
        loop {
            self.judge(root, observe::now_unix_nanos());
            if self.dead.missing() {
                self.dead.observe(&latest());
            }
            if !self.dead.missing() && self.dropped.values().all(|drop| drop.ports.is_empty()) {
                return;
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return;
            };
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
    }

    /// Check the final destination and content of every routed test file.
    ///
    /// # Errors
    /// A routed file is outstanding, damaged or delivered to another port,
    /// or an unmatched file lacks its own DMQ record.
    pub fn verify_delivery(&self) -> Result<(), crate::Error> {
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

    /// What the spots told of since this was last asked, each file taken
    /// off its Send Port's spot, as its Party takes what it is delivered,
    /// and kept by the stamp its bytes carry where this run dropped one so
    /// stamped: a file is paired with its drop by what it says, whatever it
    /// is called where it arrived. One that carries no stamp of this run's
    /// is let go of as it is seen.
    pub(super) fn resolve(&mut self) {
        // Taken whole, the record let go of at once: the spots go on telling.
        let told = std::mem::take(&mut *self.arrived.locked());
        for ((name, port), seen) in told {
            let Some(placed) = self.ports.get(&port) else {
                continue;
            };
            let Some(bytes) = taken(&placed.spot, &name) else {
                continue;
            };
            if let Some(stamp) = stamp::read(&bytes).filter(|it| self.dropped.contains_key(it)) {
                self.came.push((stamp, Came { port, seen, bytes }));
            }
        }
    }

    /// Every file that arrived since the last judgment, judged once and
    /// let go of: whole where its route sends it, elsewhere, or with other
    /// bytes; each arrival said as a recent item. What has not arrived is
    /// how long it has waited. Nothing it keeps grows with the run's age:
    /// an arrival is let go of once judged, one of no file this run dropped
    /// as it is seen, and a document no Subscription takes once it is older
    /// than [`LOST`].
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
        // A file the Send Port strike holds waits from its backoff after the
        // strike, and is said held until then (`struck.rs`).
        let held = self.held.as_ref();
        let waiting = self.dropped.values().flat_map(|dropped| {
            dropped.ports.iter().map(move |port| {
                let holding = held.filter(|strike| strike.holds(port, dropped.at));
                let from = holding.map_or(dropped.at, |strike| strike.until.max(dropped.at));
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
}
