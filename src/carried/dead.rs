//! Require a distinct DMQ Message for each deliberately unmatched file.
//! A delivery timeout, a count or an unrelated entry proves nothing.
use observe::Snapshot;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Expected {
    waiting: BTreeMap<String, String>,
    messages: BTreeSet<String>,
}

impl Expected {
    pub(super) fn expect(&mut self, file: &str, location: &str) {
        self.waiting.insert(file.to_owned(), location.to_owned());
    }

    pub(super) fn confirmed(&self) -> usize {
        self.messages.len()
    }

    pub(super) fn missing(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// How many it still waits for.
    pub(super) fn left(&self) -> usize {
        self.waiting.len()
    }

    pub(super) fn observe(&mut self, snapshot: &Snapshot) {
        for entry in snapshot.dead_messages() {
            if entry.message.is_empty() || self.messages.contains(&entry.message) {
                continue;
            }
            for [gate, evidence] in &entry.validation {
                if gate != "transport identity" {
                    continue;
                }
                let name = evidence.rsplit(['/', '\\']).next().unwrap_or_default();
                if self.waiting.get(name) == Some(&entry.location) {
                    self.waiting.remove(name);
                    self.messages.insert(entry.message.clone());
                    break;
                }
            }
        }
    }

    pub(super) fn words(&self) -> String {
        let confirmed = self.messages.len();
        let total = confirmed + self.waiting.len();
        format!("{confirmed} of {total} unmatched files confirmed in DMQ")
    }
}

#[cfg(test)]
mod tests {
    use super::{Expected, Snapshot};
    use observe::XmipDeadMessage;

    #[test]
    fn unrelated_or_repeated_evidence_cannot_cover_a_missing_message() {
        let mut expected = Expected::default();
        expected.expect("one.edi", "Orders");
        expected.expect("two.edi", "Orders");
        let mut snapshot = Snapshot::new();
        let mut report = |id: &str, name: &str, location: &str| {
            snapshot.record_dead_message(XmipDeadMessage {
                message: id.into(),
                location: location.into(),
                validation: vec![["transport identity".into(), format!("file:///drop/{name}")]],
                ..XmipDeadMessage::default()
            });
            expected.observe(&snapshot);
            expected.missing()
        };
        assert!(report("a", "one.edi", "Invoices"));
        assert!(report("a", "one.edi", "Orders"));
        assert!(report("a", "two.edi", "Orders"));
        assert!(report("b", "other.edi", "Orders"));
        assert!(!report("b", "two.edi", "Orders"));
    }
}
