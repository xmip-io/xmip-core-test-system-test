//! Every pair the Reference Environment's firewall refuses, tried once by
//! the roll in a run's first round (ADR-0028, amendment 2026-12-08: the
//! System Tests exercise every opening and every refused pair). Inbound, a
//! sender is handed a document for a node none of its openings reach, and
//! answers that it was refused; outbound, a receiver is given a Send Port of
//! a node none of its openings let through, and says once ready that it
//! refused it. Each far end audits its refusal (`super::firewall`). As
//! local processes the far end's firewall refuses; on machines, the
//! machines' own.

use configure::placed::{Placed, Placement};

use super::Externals;
use super::program::{Answer, Order};
use crate::carried::{Binding, Spot};

/// What trying one refused pair found: who tried to reach whom, where, and
/// the refusal's words, or why it was not refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trial {
    pub from: String,
    pub to: String,
    pub location: String,
    pub refused: Result<String, String>,
}

impl Externals {
    /// Whether `receiver` is to try the Send Port `placement`: the
    /// firewall opens nothing from its node to the receiver, and no port of
    /// that node was given it to try yet. With no firewall, none is.
    pub(super) fn tries_out(&self, placement: &Placement, receiver: &str) -> bool {
        let Some(firewall) = &self.firewall else {
            return false;
        };
        let opened = firewall
            .openings()
            .iter()
            .any(|one| one.from == placement.node && one.to == receiver);
        let tried = self
            .tried_out
            .iter()
            .any(|(node, to, _)| *node == placement.node && to == receiver);
        !opened && !tried
    }

    /// For each sender and each node a Receive Location of `bindings` is
    /// placed on that the firewall opens nothing from the sender to, that
    /// node's first such binding, in the order given; none with no
    /// firewall.
    #[must_use]
    pub fn refused_inbound<'b>(&self, bindings: &[&'b Binding]) -> Vec<(String, &'b Binding)> {
        let mut pairs = Vec::new();
        let Some(firewall) = &self.firewall else {
            return pairs;
        };
        for sender in &self.senders {
            let mut nodes: Vec<&str> = Vec::new();
            for binding in bindings
                .iter()
                .filter(|one| one.placement.placed == Placed::Receive)
            {
                let node = binding.placement.node.as_str();
                let opened = firewall
                    .openings()
                    .iter()
                    .any(|one| one.from == sender.name && one.to == node);
                if !opened && !nodes.contains(&node) {
                    nodes.push(node);
                    pairs.push((sender.name.clone(), *binding));
                }
            }
        }
        pairs
    }

    /// `sender` handed a document for the Receive Location `binding`, whose
    /// node the firewall opens nothing from it to: refused, in the sender's
    /// words, as it should be; let through, said as not refused.
    pub fn tried(&mut self, sender: &str, binding: &Binding) -> Trial {
        let placement = &binding.placement;
        let to = match &binding.spot {
            Spot::Folder(folder) => folder.display().to_string(),
            Spot::Listening(address) => address.clone(),
        };
        let order = Order {
            bytes: b"UNA:+.? '".to_vec(),
            to,
            name: format!("refused-{sender}-{}.edi", placement.node),
            node: placement.node.clone(),
            path: placement.folded(),
        };
        let refused = match self.senders.iter().position(|one| one.name == sender) {
            None => Err(format!("{sender} is no sender of the run")),
            Some(turn) => match self.answered(turn, &order) {
                Ok(Answer::Failed(_, words)) => Ok(words),
                Ok(Answer::Dropped(..)) => Err(format!(
                    "{sender} dropped into {} on {}, which the firewall refuses it",
                    placement.name, placement.node
                )),
                Err(problem) => Err(problem.to_string()),
            },
        };
        Trial {
            from: sender.to_string(),
            to: placement.node.clone(),
            location: placement.name.clone(),
            refused,
        }
    }

    /// Each pair a receiver was given to try, with what it said once ready:
    /// refused, in its words; or not refused, where it said nothing of it.
    #[must_use]
    pub fn refused_outbound(&self) -> Vec<Trial> {
        let mut said: Vec<(String, String, String)> = Vec::new();
        for receiver in &self.receivers {
            while let Ok(line) = receiver.said.try_recv() {
                if let Some(Answer::Failed(port, words)) = Answer::read(&line) {
                    said.push((receiver.name.clone(), port, words));
                }
            }
        }
        self.tried_out
            .iter()
            .map(|(node, receiver, port)| {
                let words = said
                    .iter()
                    .find(|(by, of, _)| by == receiver && of == port)
                    .map(|(_, _, words)| words.clone());
                Trial {
                    from: node.clone(),
                    to: receiver.clone(),
                    location: port.clone(),
                    refused: words.ok_or_else(|| {
                        format!("{receiver} said nothing of {port} on {node}: it was not refused")
                    }),
                }
            })
            .collect()
    }
}
