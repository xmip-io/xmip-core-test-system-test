//! The fault every fifty seconds on a Send Port (ADR-0028, amendments
//! 2026-10-06 and 2026-12-08): in a run as local processes, beside the
//! Receive Location the turn strikes with a document no Subscription takes,
//! one placed Send Port's folder, chosen by the turn alone
//! (`rotation::struck`), is made unwritable for the same ten seconds
//! (`crate::unwritable`). The node's writes into it are refused by the
//! operating system, as a machine's firewall meets a connect: its transport
//! counts each refused, and its Send Port tries again after its backoff,
//! the retry the Reference Environment declares, so every file arrives once
//! the strike ends. A file sent to it in the strike is held, never overdue,
//! until its backoff after the strike has passed, and judged delivered as
//! it arrives (`judging.rs`).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::Error;
use crate::rotation::{PERIOD, STRIKE, struck};
use crate::unwritable::Unwritable;

/// Each placed Send Port's folder by its name, in the order placed, and
/// where a strike is recorded while it holds; none recorded, nothing is
/// struck: the run is not one of local processes.
#[derive(Default)]
pub(super) struct SendStrike {
    folders: Vec<(String, PathBuf)>,
    record: Option<PathBuf>,
    /// The turn and the place last struck, made or refused.
    tried: Option<(u64, usize)>,
    holding: Option<Unwritable>,
}

/// The Send Port a strike holds: as its strike begins and ends, and until
/// when a file sent to it in the strike is held, its backoff after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) port: String,
    pub(super) begins: Instant,
    pub(super) ends: Instant,
    pub(super) until: Instant,
}

impl Held {
    /// Whether a file to `port` dropped at `at` is held by this strike:
    /// dropped in it, or so shortly before that its send met it.
    pub(super) fn holds(&self, port: &str, at: Instant) -> bool {
        self.port == port && at + super::GRACE > self.begins && at < self.ends
    }
}

impl SendStrike {
    /// The Send Ports placed at `folders`, none struck yet.
    pub(super) const fn new(folders: Vec<(String, PathBuf)>) -> Self {
        Self {
            folders,
            record: None,
            tried: None,
            holding: None,
        }
    }

    /// Struck from now, each strike recorded at `record` while it holds.
    pub(super) fn recorded(&mut self, record: PathBuf) {
        self.record = Some(record);
    }

    /// The Send Port the turn at `now`, in nanoseconds since the epoch,
    /// strikes: its folder made unwritable where it was not, the one before
    /// given back; nothing struck, every one writable.
    ///
    /// # Errors
    /// Where the folder cannot be made unwritable, in the system's words,
    /// once for its turn.
    pub(super) fn turn(&mut self, now: i64) -> Result<Option<Held>, Error> {
        let Some(record) = self.record.clone() else {
            return Ok(None);
        };
        let seconds = u64::try_from(now / 1_000_000_000).unwrap_or(0);
        let turn = seconds / PERIOD;
        let Some(at) = struck(self.folders.len(), seconds) else {
            self.lift();
            return Ok(None);
        };
        if self.tried == Some((turn, at)) {
            return Ok(None);
        }
        self.lift();
        self.tried = Some((turn, at));
        let (port, folder) = &self.folders[at];
        self.holding = Some(Unwritable::made(folder, &record)?);
        let end = i64::try_from((turn * PERIOD + STRIKE) * 1_000_000_000).unwrap_or(i64::MAX);
        let left = Duration::from_nanos(u64::try_from(end - now).unwrap_or_default());
        let begins = Instant::now();
        let ends = begins + left;
        Ok(Some(Held {
            port: port.clone(),
            begins,
            ends,
            until: ends + backoff(port),
        }))
    }

    /// The folder struck now, made writable again: as a strike ends, and
    /// as the run ends.
    pub(super) fn lift(&mut self) {
        self.holding = None;
    }
}

/// How long the Send Port `port` waits before it tries a failed send
/// again, as the Reference Environment declares its `retry`: none where it
/// declares none.
fn backoff(port: &str) -> Duration {
    configure::applications(crate::reference_environment::source())
        .unwrap_or_default()
        .iter()
        .flat_map(|application| &application.send_ports)
        .find(|one| one.name == port)
        .and_then(|one| one.retry.as_ref())
        .and_then(|retry| xcore::settings::duration(&retry.backoff).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::scratch;

    /// Whether a file can be written into `folder` now.
    fn writes(folder: &std::path::Path) -> bool {
        let file = folder.join("probe.edi");
        let written = std::fs::File::create_new(&file).is_ok();
        #[expect(
            clippy::let_underscore_must_use,
            reason = "a probe refused leaves no file; one written is taken away at best"
        )]
        let _ = std::fs::remove_file(&file);
        written
    }

    /// The Send Port the turn strikes is unwritable in the turn's first ten
    /// seconds and writable after, and the next turn strikes the next.
    #[test]
    fn the_struck_send_port_turns_with_the_turn_and_is_writable_after_its_strike() {
        let base = scratch("send-strike");
        let ports = [
            "Sales orders to ERP",
            "Invoices to Party-A",
            "Payments to Party-E",
        ];
        let folders: Vec<(String, PathBuf)> = ports
            .iter()
            .map(|port| {
                let folder = base.join("out").join(port.replace(' ', "-"));
                std::fs::create_dir_all(&folder).expect("the Send Port's folder");
                (port.to_string(), folder)
            })
            .collect();
        let record = base.join(crate::unwritable::RECORD);
        let mut strike = SendStrike::new(folders.clone());
        let second = |turn: u64, at: u64| i64::try_from((turn * PERIOD + at) * 1_000_000_000);
        let at = |turn, seconds| second(turn, seconds).expect("in range");
        let turned =
            |strike: &mut SendStrike, now| strike.turn(now).expect("the turn should strike");
        assert_eq!(
            turned(&mut strike, at(7, 0)),
            None,
            "struck only once recorded"
        );
        strike.recorded(record.clone());

        for turn in 7..10 {
            let held = turned(&mut strike, at(turn, 1)).expect("a strike");
            let place = usize::try_from(turn).expect("small") % ports.len();
            assert_eq!(held.port, ports[place], "by the turn alone");
            assert!(held.ends > held.begins && held.until >= held.ends);
            assert!(
                held.holds(&held.port, held.begins),
                "a file sent in the strike"
            );
            assert!(
                !held.holds(&held.port, held.ends),
                "one sent after it is not"
            );
            assert!(!held.holds(ports[(place + 1) % ports.len()], held.begins));
            for (port, folder) in &folders {
                assert_eq!(writes(folder), *port != held.port, "{port} in turn {turn}");
            }
            assert!(record.is_file(), "recorded while it holds");
            assert_eq!(
                turned(&mut strike, at(turn, STRIKE - 1)),
                None,
                "held, not made again"
            );
            assert!(!writes(&folders[place].1), "still unwritable");
            assert_eq!(
                turned(&mut strike, at(turn, STRIKE)),
                None,
                "its ten seconds over"
            );
            assert!(
                folders.iter().all(|(_, folder)| writes(folder)),
                "every one writable"
            );
            assert!(!record.exists(), "the record taken away");
        }

        // A run that ends in a strike gives its folder back.
        turned(&mut strike, at(10, 0)).expect("a strike");
        strike.lift();
        assert!(folders.iter().all(|(_, folder)| writes(folder)));
    }
}
