//! What a System Tests process audits (ADR-0062 clause 1): the roll, the
//! cluster and every node record that they started and stopped, and every
//! failure that ended one or cost it a round, through `xmip-core-audit`'s
//! [`ProgramAudit`] — the one place a record is written. Nothing here writes a
//! record of its own or reaches the operating system's log: each process
//! hands its audit the file sink and its platform's log as it starts
//! ([`program`]), and where no audit directory is configured
//! (`XMIP_AUDIT_DIRECTORY`), the audit capability sends the record to that
//! log itself.
//!
//! Each process holds its own [`ProgramAudit`], named for its image as
//! ADR-0053 names it, and watches its panics with it; these calls are how
//! the three processes say the same things the same way.

use std::collections::BTreeMap;
use std::fmt;

use audit_file::FileSink;
use node::Declaration;
use runtime::declared::{Declared, declare};
use xaudit::program_audit::ProgramAudit;
use xcore::{ExecutionPhase, Severity};

/// The audit of the process `called`, as it starts: the operating system's
/// log of this platform handed to audit for when it cannot persist
/// (ADR-0062 clause 3), and its records kept by the file sink in the
/// directory `XMIP_AUDIT_DIRECTORY` names.
#[must_use]
pub fn program(called: &str) -> ProgramAudit {
    #[cfg(windows)]
    xaudit::operating_system_log::hand(audit_windows_event_log::WindowsEventLog);
    #[cfg(unix)]
    xaudit::operating_system_log::hand(audit_syslog::Syslog);
    ProgramAudit::new(called, FileSink::stated(None))
}

/// The process declared (ADR-0053 clause 3): `declaration`, written where
/// the node says, by the runtime's one writer, and standing while what this
/// answers is held. The roll, the cluster and every node declare through
/// this, so the three say it the same way.
///
/// # Errors
///
/// When its file could not be written.
pub fn declared(declaration: &Declaration) -> Result<Declared, crate::Error> {
    declare(declaration).map_err(crate::Error::of)
}

/// The process declared as [`declared`] does, or, where its `declaration`
/// could not be made or written, that said and audited as the failure to
/// `declare`, in the words "{who}: could not declare itself: {error}". The
/// roll, the cluster, every node and every far end declare themselves
/// through this.
pub fn declared_or_failed(
    audit: &ProgramAudit,
    who: impl fmt::Display,
    declaration: Result<Declaration, crate::Error>,
) -> Option<Declared> {
    match declaration.and_then(|declaration| declared(&declaration)) {
        Ok(declared) => Some(declared),
        Err(error) => {
            fail(
                audit,
                "declare",
                format_args!("{who}: could not declare itself: {error}"),
            );
            None
        }
    }
}

/// Record that the process started, with what it was started as.
pub fn start(audit: &ProgramAudit, properties: &[(&str, &str)]) {
    kept(audit.record(
        "start",
        ExecutionPhase::Begin,
        Severity::Information,
        None,
        owned(properties),
    ));
}

/// Record that the process stopped as it meant to.
pub fn stop(audit: &ProgramAudit, properties: &[(&str, &str)]) {
    kept(audit.record(
        "stop",
        ExecutionPhase::Finished,
        Severity::Information,
        None,
        owned(properties),
    ));
}

/// Say `problem` on stderr, as the process always has, and record it as the
/// failure of `action`: a failure is never only on a screen (ADR-0062
/// clause 4). Text, an [`Error`](crate::Error) or `format_args!` alike.
pub fn fail(audit: &ProgramAudit, action: &str, problem: impl fmt::Display) {
    let problem = problem.to_string();
    eprintln!("{problem}");
    kept(audit.failed(action, &problem));
}

/// Record that `action` was refused, as `said` says, with what was refused
/// in `properties`: a warning, never a failure of the program, which went
/// on (a firewall's drop, ADR-0028, amendment 2026-12-08).
pub fn refused(audit: &ProgramAudit, action: &str, said: &str, properties: &[(&str, &str)]) {
    kept(audit.record(
        action,
        ExecutionPhase::Failure,
        Severity::Warning,
        Some(said),
        owned(properties),
    ));
}

/// A record neither the sink nor the operating system's log kept is said on
/// stderr, the last place left.
fn kept<T>(outcome: Result<T, xaudit::AuditError>) {
    if let Err(error) = outcome {
        eprintln!("audit: {error}");
    }
}

fn owned(properties: &[(&str, &str)]) -> BTreeMap<String, String> {
    properties
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect()
}

/// A planned disruption or its recovery, scoped to this run's cluster and stress level.
pub fn disruption(audit: &ProgramAudit, mode: &str, said: &str, node: &str, turn: u64) {
    kept(audit.record(
        mode,
        ExecutionPhase::Execute,
        Severity::Information,
        Some(said),
        owned(&[("node", node), ("disruption", &turn.to_string())]),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::{cluster_name, scratch};

    /// The test cluster's name, and its roll's program name.
    fn named() -> (String, String) {
        let cluster = cluster_name().expect("the test cluster should be named");
        let roll = crate::image::named(&cluster, "roll");
        (cluster, roll)
    }

    #[test]
    fn a_process_records_its_start_failure_and_stop_where_it_was_told() {
        let directory = scratch("process-audit");
        let (cluster, roll) = named();
        let audit = ProgramAudit::new(&roll, Some(FileSink::new(&*directory)));

        start(
            &audit,
            &[("cluster", cluster.as_str()), ("stress", "normal")],
        );
        fail(&audit, "publish", "could not write the snapshot");
        stop(&audit, &[("rounds", "3")]);

        let text = std::fs::read_to_string(FileSink::new(&*directory).path())
            .expect("the audit file should be read");
        let program = format!("program = \"{roll}\"");
        let property = format!("\"cluster\" = \"{cluster}\"");
        for said in [
            program.as_str(),
            "action = \"start\"",
            property.as_str(),
            "action = \"publish\"",
            "could not write the snapshot",
            "action = \"stop\"",
            "\"rounds\" = \"3\"",
        ] {
            assert!(text.contains(said), "{said} in {text}");
        }
    }
}
