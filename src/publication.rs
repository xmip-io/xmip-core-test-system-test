//! [`Publication`]: the three files a roll publishes each round — snapshot,
//! history and activity — and the run header every snapshot carries. The
//! paths are the cmdlet's or the roll's own defaults, decided once
//! (`environment.rs`); the header says what the run was started with.
//!
//! A file that cannot be written costs the monitors that round and is
//! audited as the roll's failure to `publish` (ADR-0062), not only said on
//! stderr.

use std::path::{Path, PathBuf};

use observe::publication::write_atomic;
use observe::{Activity, History, Run, Snapshot, Topology};
use xaudit::program_audit::ProgramAudit;

use crate::Error;
use crate::environment::{publish_area, publish_paths};
use crate::process_audit;
use crate::report::{activity_toml, history_toml, roll_toml};

/// Where one roll publishes, and the run it publishes under.
pub struct Publication {
    /// The snapshot the prompt, the CLI and the GUI read.
    pub snapshot: PathBuf,
    /// The history the monitors draw curves from.
    pub history: PathBuf,
    /// The recent activity the monitors list.
    pub activity: PathBuf,
    run: Run,
    audit: ProgramAudit,
}

impl Publication {
    /// Where the roll of `cluster` publishes, with the run it publishes
    /// under, auditing a failed write into `audit`.
    #[must_use]
    pub fn of(cluster: &str, run: Run, audit: ProgramAudit) -> Self {
        let (snapshot, history, activity) = publish_paths(cluster, &publish_area());
        Self {
            snapshot,
            history,
            activity,
            run,
            audit,
        }
    }

    /// A file called `name` beside the snapshot — where the cluster process
    /// publishes its own.
    #[must_use]
    pub fn beside(&self, name: &str) -> PathBuf {
        self.snapshot.with_file_name(name)
    }

    /// One round's snapshot, history and activity, each written atomically.
    pub fn round(
        &self,
        root: &str,
        snapshot: &Snapshot,
        topology: Option<Topology>,
        history: &History,
        activity: &Activity,
    ) {
        let text = roll_toml(root, snapshot, topology, Some(self.run.clone()));
        self.write(&self.snapshot, text, "snapshot");
        self.write(&self.history, history_toml(root, history), "history");
        self.write(&self.activity, activity_toml(root, activity), "activity");
    }

    /// Keep the final evidence for reports, but tell followers that sampling stopped.
    pub fn ended(&self, root: &str) {
        let result = std::fs::read_to_string(&self.snapshot)
            .map_err(Error::of)
            .and_then(|text| ended_snapshot(&text, root, &self.run));
        self.write(&self.snapshot, result, "end of test");
    }

    /// `contents` written to `path`; where it could not be made or written,
    /// the last good file stays and the failure is audited.
    fn write(&self, path: &Path, contents: Result<String, Error>, what: &str) {
        let written = contents.and_then(|text| write_atomic(path, &text).map_err(Error::of));
        if let Err(error) = written {
            let to = path.display();
            process_audit::fail(
                &self.audit,
                "publish",
                format_args!("could not write the {what} to {to}: {error}"),
            );
        }
    }
}

fn ended_snapshot(text: &str, root: &str, run: &Run) -> Result<String, Error> {
    let mut last = observe::Publication::read(text).map_err(Error::told)?;
    if last.node != root || last.run.as_ref() != Some(run) {
        return Err(Error::told("the snapshot belongs to another run"));
    }
    last.records.push(observe::HealthRecord {
        scope: format!("{root}/test/ended"),
        health: observe::Health::Paused,
        severity: 0,
        evidence: String::from("Test ended"),
        observed_unix_nanos: observe::now_unix_nanos(),
    });
    last.to_toml().map_err(Error::told)
}

impl std::fmt::Debug for Publication {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Publication")
            .field("snapshot", &self.snapshot)
            .field("history", &self.history)
            .field("activity", &self.activity)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ending_preserves_the_run_and_marks_only_its_own_cluster() {
        let run = Run::default();
        let root = &crate::support::cluster_root();
        let text = observe::Publication::whole("test", root, &Snapshot::new())
            .with_run(Some(run.clone()))
            .to_toml()
            .expect("valid test publication");
        assert!(ended_snapshot(&text, &crate::support::scope("other"), &run).is_err());
        let ended = ended_snapshot(&text, root, &run).expect("valid test publication");
        let last = observe::Publication::read(&ended).expect("valid test publication");
        assert_eq!(last.run, Some(run));
        assert_eq!(last.records[0].scope, format!("{root}/test/ended"));
    }
}
