//! Run one business suite against every shipped cluster's placement and access rules.
//! Execution is in process. No external machine, bank or staff account is changed.

use std::path::Path;
use std::sync::OnceLock;

use configure::placed::{Placed, running::runs};
use context::Context;
use process::program::Work;
use process::{Act, Arrival, Compiled, DesignFormat, Event, Flow, Instance, NoResources, Outcome};
use xcore::{Purpose, ScalarValue, Word};
use xfirewall::Direction;

mod factory;
mod orders;
mod people;
mod returns;

struct Environment {
    name: String,
    workers: Vec<String>,
}

fn environments() -> &'static [Environment] {
    static ALL: OnceLock<Vec<Environment>> = OnceLock::new();
    ALL.get_or_init(|| {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("configuration");
        let mut files: Vec<_> = directory
            .read_dir()
            .expect("environments")
            .map(|entry| entry.expect("cluster").path())
            .filter(|file| file.extension().is_some_and(|ext| ext == "xmip"))
            .collect();
        files.sort();
        assert_ne!(
            files.len(),
            0,
            "no .xmip environments in {}",
            directory.display()
        );
        files.iter().map(|file| environment(file)).collect()
    })
}

fn environment(path: &Path) -> Environment {
    let source = std::fs::read_to_string(path).expect("configuration");
    let placement = runs(&source).expect("configured placement");
    let mut workers = Vec::new();
    for running in &placement.running {
        let at = &running.placement;
        if at.placed == Placed::Process && !workers.contains(&at.node) {
            workers.push(at.node.clone());
        }
    }
    assert!(!workers.is_empty(), "no Work Process placement in {path:?}");
    let parties = crate::parties::Parties::of(&source).expect("Parties");
    for purpose in [Purpose::Receive, Purpose::Send] {
        let identity = parties
            .all()
            .iter()
            .flat_map(|party| &party.identities)
            .find(|id| id.purpose.allows(purpose))
            .expect("directional identity");
        assert!(
            parties
                .holding(&identity.mechanism, purpose, &identity.value)
                .is_some()
        );
        assert!(
            parties
                .holding(&identity.mechanism, purpose, "unregistered-identity")
                .is_none()
        );
    }
    let rules = xfirewall::beside(&source, path)
        .expect("firewall")
        .expect("configured firewall");
    rules.agrees(&source).expect("capabilities and permissions");
    for (direction, role) in [
        (Direction::Inbound, Placed::Receive),
        (Direction::Outbound, Placed::Send),
    ] {
        let mut tested = 0;
        for opening in rules
            .openings()
            .iter()
            .filter(|opening| opening.direction == direction)
        {
            if !placement.running.iter().any(|running| {
                let at = &running.placement;
                at.placed == role && at.node == opening.node()
            }) {
                continue;
            }
            rules
                .let_through(&opening.from, &opening.to, &opening.place)
                .expect("allowed");
            let denied = match direction {
                Direction::Inbound => rules.let_through("unlisted", &opening.to, &opening.place),
                Direction::Outbound => rules.let_through(&opening.from, "unlisted", &opening.place),
            };
            assert!(denied.is_err());
            tested += 1;
        }
        assert!(tested > 0, "no {direction:?} boundary tested in {path:?}");
    }
    Environment {
        name: path.display().to_string(),
        workers,
    }
}

struct Case<'a> {
    flows: &'a [Compiled],
    steps: usize,
    instance: Instance,
    turn: u128,
    site: &'a Environment,
    first: usize,
}

fn exercise(source: &str, scenario: impl Fn(&mut Case<'_>)) {
    let program = process_bpmn::Bpmn
        .compile(source, &NoResources)
        .expect("compile BPMN");
    for site in environments() {
        let flows: Vec<_> = site
            .workers
            .iter()
            .map(|_| Compiled::new(program.clone()).expect("executable process"))
            .collect();
        for first in 0..site.workers.len() {
            let mut case = Case {
                flows: &flows,
                steps: program.nodes.len(),
                instance: Instance::new(),
                turn: 0,
                site,
                first,
            };
            scenario(&mut case);
            assert_eq!(
                case.instance.state(),
                process::State::Completed,
                "{}",
                site.name
            );
        }
    }
}

/// `values` as a Work Process reads them: each the property of the Message.
fn read(values: &[(&str, &str)]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|(key, value)| (format!("message.{key}"), (*value).to_string()))
        .collect()
}

impl Case<'_> {
    fn index(&self) -> usize {
        (self.first + self.turn as usize) % self.flows.len()
    }

    fn refuse(&self, key: &str, values: &[(&str, &str)], reason: process::Refused) {
        let checkpoint = process::form::written(&self.instance);
        let mut instance = process::form::read(&checkpoint).expect("restore");
        let event = Event::Arrived(Arrival {
            message: 1001,
            keys: vec![(0, key.into())],
            values: read(values),
        });
        let result = self.flows[self.index()].advance(&mut instance, &event, 0);
        assert_eq!(result.err(), Some(reason));
        assert_eq!(checkpoint, process::form::written(&instance));
    }

    /// Restore the previous turn's actual binary checkpoint before each Message.
    fn event(&mut self, values: &[(&str, &str)], expected: Option<&str>) -> Context {
        let index = self.index();
        let worker = &self.site.workers[index];
        if self.turn > 0 {
            self.instance = process::form::read(&process::form::written(&self.instance))
                .expect("restore instance");
        }
        self.turn += 1;
        let mut context = Context::new();
        for (key, value) in values {
            context = context.with_value(Word::given(key), ScalarValue::Text(Word::given(value)));
        }
        let mut arrival = Arrival {
            message: 2 * self.turn,
            keys: vec![(0, "case-42".into())],
            values: read(values),
        };
        let mut event = Event::Arrived(arrival.clone());
        let mut published = Vec::new();
        for step in 0..=self.steps {
            assert!(step < self.steps, "cycle without waiting for input");
            let acts = self.flows[index]
                .advance(&mut self.instance, &event, 0)
                .expect("advance");
            let mut next = None;
            for act in acts {
                match act {
                    Act::Work {
                        node,
                        work: Work::Assign(assignments),
                        ..
                    } => {
                        assert!(next.is_none(), "multiple assignments in one turn");
                        context = assign::apply(context, &assignments);
                        arrival.message += 1;
                        next = Some(Event::Done {
                            node,
                            made: vec![arrival.clone()],
                        });
                    }
                    Act::Publish { message } => {
                        assert_eq!(message, arrival.message);
                        published.push(context.get("Decision").cloned().expect("decision"));
                    }
                    Act::Ended(Outcome::Completed) => {}
                    other => panic!("unexpected action {other:?}"),
                }
            }
            let Some(answer) = next else { break };
            event = answer;
        }
        let wanted: Vec<_> = expected
            .into_iter()
            .map(|v| ScalarValue::Text(Word::given(v)))
            .collect();
        assert_eq!(published, wanted, "{} via {worker}", self.site.name);
        context
    }

    fn expect(&mut self, values: &[(&str, &str)], decision: &str) -> Context {
        self.event(values, Some(decision))
    }
}
