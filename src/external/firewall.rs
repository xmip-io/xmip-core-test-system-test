//! The firewall a far end meets as local processes, where nothing else
//! stands between it and a node (ADR-0028, amendment 2026-12-08: *And now
//! you have an illusory firewall*). A far end started with `--firewall`
//! asks the Reference Environment's firewall (`configure::firewall`, the one
//! check the Firewall Report tries too) before it drops into a Receive
//! Location or takes from a Send Port, and one no opening lets through is
//! refused and audited, as a firewall would drop it. On machines the
//! machines' own firewall does it, and no far end is started so.

use configure::firewall::{Firewall, Place};
use xaudit::program_audit::ProgramAudit;

use super::program::{Order, Port};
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

impl<'a> Guard<'a> {
    /// The far end `name` behind the Reference Environment's firewall,
    /// refusals recorded in `audit`.
    ///
    /// # Errors
    /// Where the firewall's file does not read.
    pub fn new(name: &'a str, audit: &'a ProgramAudit) -> Result<Self, String> {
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
    pub fn dropping(&self, order: &Order) -> Result<(), String> {
        self.crossing(self.name, &order.node, &order.path)
    }

    /// Whether `port` may be taken from: its node reaching this receiver at
    /// its path.
    ///
    /// # Errors
    /// The firewall's refusal, in its one sentence, audited.
    pub fn taking(&self, port: &Port) -> Result<(), String> {
        self.crossing(&port.node, self.name, &port.path)
    }

    fn crossing(&self, from: &str, to: &str, path: &str) -> Result<(), String> {
        let place = Place::Path(path.to_string());
        self.firewall
            .let_through(from, to, &place)
            .map(|_| ())
            .map_err(|refused| {
                let crossing = [("from", from), ("to", to), ("path", path)];
                process_audit::refused(self.audit, REFUSED, &refused, &crossing);
                refused
            })
    }
}

#[cfg(test)]
mod tests {
    use audit_file::FileSink;
    use xaudit::audit_query::AuditQuery;
    use xaudit::audit_store;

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

    /// EXTTX2 carries Party-C's documents into RX2 and RX3, and reaches RX1
    /// nowhere: its drop there is refused in the firewall's sentence and
    /// audited with what was refused; RX2 takes it.
    #[test]
    fn a_far_end_is_let_through_its_opening_and_refused_and_audited_elsewhere() {
        let base = scratch("firewall-guard");
        let audit = ProgramAudit::new("xmip-system-test-external", FileSink::stated(Some(&base)));
        let guard = Guard::new("EXTTX2", &audit).expect("the firewall reads");
        guard
            .dropping(&order("RX2", "sales-orders-from-party-c"))
            .expect("its opening");
        let refused = guard
            .dropping(&order("RX1", "sales-orders-from-party-a"))
            .expect_err("no opening");
        assert!(refused.starts_with("REFUSED by the firewall"), "{refused}");
        let receiver = Guard::new("EXTRX1", &audit).expect("the firewall reads");
        let port = |node: &str, path: &str| Port {
            name: path.to_string(),
            folder: base.join(path),
            node: node.to_string(),
            path: path.to_string(),
        };
        receiver
            .taking(&port("TX1", "order-responses-to-party-a"))
            .expect("its opening");
        assert!(
            receiver
                .taking(&port("WP2", "item-master-to-party-d"))
                .is_err()
        );
        let file = audit_store::stated(Some(&base)).expect("a file");
        let query = AuditQuery::from_pairs([("action", REFUSED)]).expect("a query");
        let page = audit_store::ask(&file, &query).expect("read");
        assert_eq!(page.matched, 2);
        let first = &page.records[0];
        assert_eq!(
            (
                first.properties["from"].as_str(),
                first.properties["to"].as_str()
            ),
            ("EXTTX2", "RX1")
        );
    }
}
