//! Panic loses every owned child at the half-minute between handovers.
//! The roll, its evidence and its original launch configuration stay up.
use super::{Chaos, Duration, ProgramAudit, State, Stress, Targets, process_audit};

#[derive(Debug)]
pub(super) struct Blackout {
    pub(super) recovering: bool,
    next: Duration,
}

impl Blackout {
    // Skip a missed blackout if a previous election has not settled.
    pub(super) fn defer(&mut self, now: Duration) {
        if now >= self.next {
            self.next = Duration::from_secs(30 + ((now.as_secs() - 30) / 120 + 1) * 120);
        }
    }

    pub(super) fn new(level: Stress) -> Self {
        Self {
            recovering: false,
            next: if level == Stress::Panic {
                Duration::from_secs(150)
            } else {
                Duration::MAX
            },
        }
    }
}

impl Chaos {
    pub(super) fn reserved(&self, targets: &impl Targets, index: usize) -> bool {
        self.managed_storage
            && targets
                .capability(index)
                .roles()
                .contains(&node::NodeRole::Storage)
    }

    pub(super) fn blackout_due(&self, now: Duration) -> bool {
        !self.ending
            && self.failed.is_none()
            && !self.blackout.recovering
            && now >= self.blackout.next
    }

    pub(super) fn cut_power(
        &mut self,
        targets: &mut impl Targets,
        names: &[String],
        now: Duration,
        audit: &ProgramAudit,
    ) {
        self.turn += 1;
        self.blackout.recovering = true;
        // Anchor to the start, skipping any missed periods.
        self.blackout.defer(now);
        let until = now + Duration::from_secs(5);
        let deadline = now + crate::served::STOPPING;
        for (index, name) in names.iter().enumerate() {
            let stop = targets.running(index).and_then(|running| {
                if running {
                    targets.interrupt(index)?;
                }
                Ok(if running {
                    State::Stopping {
                        deadline,
                        until,
                        killed: true,
                    }
                } else {
                    State::Offline { until }
                })
            });
            match stop {
                Ok(state) => self.states[index] = state,
                Err(error) => {
                    let why = format!("blackout failed for {name}: {error}");
                    self.states[index] = State::Failed;
                    self.failed = Some(why.clone());
                    process_audit::fail(audit, "panic", why);
                }
            }
        }
        println!(
            "Panic blackout at {now:?} across {} test nodes",
            names.len()
        );
        self.event(audit, "cluster", "blackout injected");
    }
}
