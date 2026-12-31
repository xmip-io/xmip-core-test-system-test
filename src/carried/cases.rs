//! One outstanding Stream per business case. Each matching receipt unlocks
//! the next input. The decision expected by the test never travels in the input.

use super::scenarios::{SCENARIOS, Scenario};
use super::{Carried, Error, IncomingStream, Location, stamp};

pub(super) struct Case {
    scenario: &'static Scenario,
    location: usize,
    process: String,
    key: String,
    event: usize,
    pending: Option<String>,
    completed: u64,
}

pub(super) fn configured(drops: &[Location]) -> Result<Vec<Case>, Error> {
    let source = crate::reference_environment::source();
    let inputs: std::collections::BTreeMap<String, Vec<String>> =
        toml::from_str(include_str!("../../processes/inputs.toml"))
            .map_err(|why| Error::refused(format!("Business inputs: {why}")))?;
    let mut cases = Vec::new();
    for app in configure::applications(source).map_err(Error::told)? {
        for process in &app.work_processes {
            let Some(scenario) = SCENARIOS
                .iter()
                .find(|case| process.module.as_deref() == Some(case.module))
            else {
                continue;
            };
            let mut locations = drops.iter().enumerate().filter(|(_, drop)| {
                let placement = &drop.binding.placement;
                placement.application == app.name
                    && inputs
                        .get(&placement.name)
                        .is_some_and(|list| list.iter().any(|name| name == scenario.name))
            });
            let Some((location, _)) = locations.next() else {
                return Err(Error::refused(format!(
                    "No test input for {}",
                    scenario.name
                )));
            };
            if locations.next().is_some() {
                return Err(Error::refused(format!(
                    "Ambiguous input for {}",
                    scenario.name
                )));
            }
            cases.push(Case {
                scenario,
                location,
                process: process.name.clone(),
                key: String::new(),
                event: 0,
                pending: None,
                completed: 0,
            });
        }
    }
    Ok(cases)
}

impl Case {
    pub(super) fn received(&mut self, stamp: &str) {
        if self.pending.as_deref() != Some(stamp) {
            return;
        }
        self.pending = None;
        self.event += 1;
        if self.event == self.scenario.events.len() {
            self.event = 0;
            self.completed += 1;
        }
    }

    fn incoming(&self) -> IncomingStream {
        let step = self.event + 1;
        let module = self.scenario.module;
        let fields = self.scenario.events[self.event].0;
        let key = &self.key;
        let bytes = format!(
            "UNB+UNOC:3+SOURCE+{module}+270101:1200+1'UNH+1+GENRAL:D:96A:UN'\
             BGM+1+{key}+{step}'FTX+{fields}'UNT+4+1'UNZ+1+1'"
        )
        .into_bytes();
        IncomingStream {
            stem: format!("{module}-{key}-{step}"),
            bytes,
        }
    }
}

impl Carried {
    pub(super) fn business_round(
        &mut self,
        root: &str,
        now: i64,
        pending: &mut [usize],
        failed: &mut Vec<(usize, String)>,
        draining: bool,
    ) {
        let mut next = 0;
        for index in 0..self.cases.len() {
            let case = &mut self.cases[index];
            let at = case.location;
            if case.pending.is_some() || (draining && case.event == 0) {
                continue;
            }
            if !draining
                && (self.drops[at].ordinary_due
                    || self.pending_limit.is_some_and(|limit| pending[at] >= limit))
            {
                continue;
            }
            let stamp = stamp::of(&self.run, self.next);
            if case.event == 0 {
                case.key.clone_from(&stamp);
            }
            let incoming = case.incoming();
            let expected = case.scenario.events[case.event].1;
            let ports = self
                .streams
                .business_ports(&incoming.bytes, &case.process, expected);
            match ports.and_then(|ports| self.offer(root, at, &incoming, ports, now)) {
                Ok(()) => {
                    pending[at] += 1;
                    // Reserve the next opening for an ordinary stream if this
                    // case consumed the last slot at the Location.
                    self.drops[at].ordinary_due = self.pending_limit == Some(pending[at]);
                    next = index + 1;
                    self.cases[index].pending = Some(stamp);
                }
                Err(problem) => failed.push((at, problem.to_string())),
            }
        }
        // A tight window must eventually admit every design at the same Location.
        self.cases.rotate_left(next);
    }

    pub(super) fn verify_business(&self) -> Result<(), Error> {
        for case in &self.cases {
            if case.completed == 0 || case.event != 0 || case.pending.is_some() {
                return Err(Error::refused(format!(
                    "{} case {} awaits {} after {} completed cases",
                    case.scenario.name,
                    case.key,
                    case.scenario.events[case.event].1,
                    case.completed
                )));
            }
        }
        Ok(())
    }

    /// The current case reference and whether the design needs a follow-up.
    pub fn business_keys(&self) -> impl Iterator<Item = (&str, &str, bool)> {
        self.cases.iter().map(|case| {
            (
                case.process.as_str(),
                case.key.as_str(),
                case.scenario.events.len() > 1,
            )
        })
    }

    /// Whole cases received at their configured destinations, by design.
    pub fn business_receipts(&self) -> impl Iterator<Item = (&str, u64)> {
        self.cases
            .iter()
            .map(|case| (case.process.as_str(), case.completed))
    }
}
