//! Bind the test interchange's positional fields to the design's business names.
//! Only the named inputs are read. Decisions always come from the compiled unit.

use assign::AssignmentValue;
use process::program::Work;
use process::{Act, Arrival, Compiled, Declared, Event, Flow, Instance, Refused};
use xcore::ScalarValue;

pub(super) struct Business {
    flow: Compiled,
    declared: Declared,
    fields: Vec<String>,
}

impl Business {
    #[expect(
        clippy::expect_used,
        reason = "a malformed build must fail opening the module"
    )]
    pub(super) fn open(bytes: &[u8], fields: &'static str) -> Self {
        let program = process::form::read(bytes).expect("compiled business process");
        let flow = Compiled::new(program).expect("checked program");
        let fields: Vec<String> = fields
            .split_whitespace()
            .map(|field| format!("message.{field}"))
            .collect();
        let mut declared = flow.declared().clone();
        declared.reads = (1..=fields.len())
            .map(|index| format!("message.edi(\"FTX/{index}\")"))
            .collect();
        Self {
            flow,
            declared,
            fields,
        }
    }

    fn bind(&self, arrival: &mut Arrival) {
        arrival.values.retain_mut(|(name, value)| {
            let Some(index) = self.declared.reads.iter().position(|key| key == name) else {
                return false;
            };
            self.fields[index].clone_into(name);
            !value.is_empty()
        });
    }
}

impl Flow for Business {
    fn declared(&self) -> &Declared {
        &self.declared
    }

    fn advance(
        &self,
        instance: &mut Instance,
        event: &Event,
        now: i128,
    ) -> Result<Vec<Act>, Refused> {
        let mut event = event.clone();
        let inputs = match &mut event {
            Event::Arrived(one) => std::slice::from_mut(one),
            Event::Done { made, .. } => made.as_mut_slice(),
            _ => &mut [],
        };
        for input in inputs {
            self.bind(input);
        }
        let mut acts = self.flow.advance(instance, &event, now)?;
        // Assignment reads Message Context. Resolve copies from the current
        // interchange before the runtime builds the next Message generation.
        for act in &mut acts {
            if let Act::Work {
                work: Work::Assign(copies),
                ..
            } = act
            {
                for copy in copies {
                    if let AssignmentValue::Context(key) = &copy.value
                        && let Some(value) =
                            instance.read_value(expression::context_name(key).text())
                    {
                        copy.value =
                            AssignmentValue::Literal(ScalarValue::Text(xcore::Word::given(value)));
                    }
                }
            }
        }
        Ok(acts)
    }
}
