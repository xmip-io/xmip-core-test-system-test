//! The firewall a far end meets as local processes, where nothing else
//! stands between it and a node (ADR-0028, amendment 2026-12-08: *And now
//! you have an illusory firewall*). A far end started with `--firewall`
//! asks the Reference Environment's firewall (`xmip-core-firewall`, the one
//! check the Permission, Firewall & Proxy Report tries too) before it drops into a Receive
//! Location or takes from a Send Port, and one no opening lets through is
//! refused and audited, as a firewall would drop it. On machines the
//! machines' own firewall does it, and no far end is started so.

use xaudit::program_audit::ProgramAudit;
use xfirewall::{Firewall, Place};

use super::program::{Order, Port};
use crate::Error;
use crate::process_audit;

/// The action a refusal is audited under.
pub const REFUSED: &str = "firewall.refused";

/// A far end behind the firewall: its name, the firewall, and the audit a
/// refusal is recorded in.
pub struct Guard<'a> {
    name: &'a str,
    firewall: Firewall,
    audit: &'a ProgramAudit,
}

impl std::fmt::Debug for Guard<'_> {
    /// Its name and its firewall: the audit is another owner's and says
    /// nothing of itself.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Guard")
            .field("name", &self.name)
            .field("firewall", &self.firewall)
            .finish_non_exhaustive()
    }
}

impl<'a> Guard<'a> {
    /// The far end `name` behind the Reference Environment's firewall,
    /// refusals recorded in `audit`.
    ///
    /// # Errors
    /// Where the firewall's file does not read.
    pub fn new(name: &'a str, audit: &'a ProgramAudit) -> Result<Self, Error> {
        Ok(Self {
            name,
            firewall: crate::reference_environment::firewall()?,
            audit,
        })
    }

    /// Whether `order` may be dropped: this sender reaching the order's
    /// node at its path.
    ///
    /// # Errors
    /// The firewall's refusal, in its one sentence, audited.
    pub fn dropping(&self, order: &Order) -> Result<(), Error> {
        self.crossing(self.name, &order.node, &order.path)
    }

    /// Whether `port` may be taken from: its node reaching this receiver at
    /// its path.
    ///
    /// # Errors
    /// The firewall's refusal, in its one sentence, audited.
    pub fn taking(&self, port: &Port) -> Result<(), Error> {
        self.crossing(&port.node, self.name, &port.path)
    }

    fn crossing(&self, from: &str, to: &str, path: &str) -> Result<(), Error> {
        let place = Place::Path(path.to_string());
        self.firewall
            .let_through(from, to, &place)
            .map(|_| ())
            .map_err(|refused| {
                let crossing = [("from", from), ("to", to), ("path", path)];
                process_audit::refused(self.audit, REFUSED, &refused, &crossing);
                Error::told(refused)
            })
    }
}

#[cfg(test)]
mod tests {
    use audit_file::FileSink;
    use xaudit::audit_query::AuditQuery;
    use xaudit::audit_store;
    use xfirewall::{Direction, Opening};

    use super::*;
    use crate::support::scratch;

    fn order(node: &str, path: &str) -> Order {
        Order {
            bytes: b"UNB+UNOC:3'".to_vec(),
            to: "drop".to_string(),
            name: "x.edi".to_string(),
            node: node.to_string(),
            path: path.to_string(),
        }
    }

    /// An opening in `direction` at a path, and another at a path that the
    /// first one's far end has no opening to: what the firewall lets through
    /// and what it refuses, read from what it declares.
    fn crossings(firewall: &Firewall, direction: Direction) -> (&Opening, &Opening) {
        let at_a_path =
            |one: &&Opening| one.direction == direction && matches!(one.place, Place::Path(_));
        let all = firewall.openings();
        let opened = all.iter().find(at_a_path).expect("an opening at a path");
        let through = |one: &Opening| match direction {
            Direction::Inbound => firewall.let_through(&opened.from, &one.to, &one.place),
            Direction::Outbound => firewall.let_through(&one.from, &opened.to, &one.place),
        };
        let closed = all
            .iter()
            .filter(at_a_path)
            .find(|one| through(one).is_err())
            .expect("a crossing no opening lets through");
        (opened, closed)
    }

    /// A sender the firewall lets into one node's Location and not into
    /// another's is let through the one, and refused at the other in the
    /// firewall's sentence and audited with what was refused; a receiver
    /// likewise for what it takes.
    #[test]
    fn a_far_end_is_let_through_its_opening_and_refused_and_audited_elsewhere() {
        let base = scratch("firewall-guard");
        let audit = ProgramAudit::new("xmip-system-test-external", FileSink::stated(Some(&base)));
        let firewall = crate::reference_environment::firewall().expect("the firewall reads");
        let (opened, closed) = crossings(&firewall, Direction::Inbound);
        let guard = Guard::new(&opened.from, &audit).expect("the firewall reads");
        let into = |one: &Opening| order(&one.to, &one.place.to_string());
        guard.dropping(&into(opened)).expect("its opening");
        let refused = guard
            .dropping(&into(closed))
            .expect_err("no opening should let it through")
            .to_string();
        assert!(refused.starts_with("REFUSED by the firewall"), "{refused}");
        let (taken, kept) = crossings(&firewall, Direction::Outbound);
        let receiver = Guard::new(&taken.to, &audit).expect("the firewall reads");
        let port = |one: &Opening| Port {
            name: one.place.to_string(),
            folder: base.join(one.place.to_string()),
            node: one.from.clone(),
            path: one.place.to_string(),
        };
        receiver.taking(&port(taken)).expect("its opening");
        assert!(receiver.taking(&port(kept)).is_err());
        let file = audit_store::stated(Some(&base)).expect("a file");
        let query = AuditQuery::from_pairs([("action", REFUSED)]).expect("a query");
        let page = audit_store::ask(&file, &query).expect("read");
        let mut audited: Vec<(&str, &str)> = page
            .records
            .iter()
            .map(|one| {
                (
                    one.properties["from"].as_str(),
                    one.properties["to"].as_str(),
                )
            })
            .collect();
        audited.sort_unstable();
        let mut crossed = [
            (opened.from.as_str(), closed.to.as_str()),
            (kept.from.as_str(), taken.to.as_str()),
        ];
        crossed.sort_unstable();
        assert_eq!(audited, crossed, "each refusal audited, from and to");
    }
}
