//! What the roll has judged of every file dropped over one protocol: each
//! taken by exactly one receiving node, in its grace or late and how late,
//! the split between them and the slowest take, or each taken twice and by
//! whom and each never taken (the owner, 2026-10-13: *only one Rn should
//! win*).
//!
//! A file is judged once its [`GRACE`] has passed and a node has signed it,
//! by when the first signature was written: in time, or late. One no node
//! has signed waits, said waiting, until [`LONGEST`] has passed, and is
//! then never taken. Until 2026-12-06 every file was judged at its grace
//! and its records cleared, so a file taken after it was said never taken
//! and its signature was left behind (open problem 285).

use std::borrow::Borrow;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, SystemTime};

use observe::{Health, HealthRecord};

use super::{DropBox, GRACE, LONGEST};
use crate::parties::Parties;

/// How many files a judgment names before it counts the rest.
const NAMED: usize = 8;

/// What the roll has judged of every file dropped so far over one protocol.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Judged {
    pub files: u64,
    /// The files each receiving node took, by its name.
    pub by_node: BTreeMap<String, u64>,
    /// Each file taken more than once: `<party>/<file>` and who took it.
    pub twice: Vec<(String, Vec<String>)>,
    /// Each file nobody took within [`LONGEST`].
    pub never: Vec<String>,
    /// Each file taken once, after its grace, and how long after its drop.
    pub late: Vec<(String, Duration)>,
    /// The longest any file judged waited to be taken.
    pub slowest: Duration,
    /// The files past their grace and taken by no node yet, as the last
    /// judgment found them.
    pub waiting: Vec<String>,
}

impl Judged {
    /// Judge every file dropped over `protocol` longer than [`GRACE`]
    /// before `now` that a node signed, and every one longer than
    /// [`LONGEST`] before it, and clear their records; the rest past their
    /// grace are waiting.
    pub fn judge(
        &mut self,
        drop_box: &DropBox,
        protocol: &str,
        parties: &Parties,
        now: SystemTime,
    ) {
        self.waiting.clear();
        for party in parties.names() {
            let Ok(dropped) = std::fs::read_dir(drop_box.dropped(protocol, party)) else {
                continue;
            };
            for record in dropped.flatten() {
                let Some(at) = written(&record) else {
                    continue;
                };
                let age = now.duration_since(at).unwrap_or_default();
                if age < GRACE {
                    continue;
                }
                let name = record.file_name();
                let file = name.to_string_lossy();
                let signed = drop_box.won(protocol, party, &file);
                let named = format!("{party}/{file}");
                if !self.by_signatures(&signed, &named, at) {
                    if age < LONGEST {
                        self.waiting.push(named);
                        continue;
                    }
                    self.never.push(named);
                }
                self.files += 1;
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "a record left behind is judged again and said never taken, so \
                              the loss shows in the judgment's words"
                )]
                {
                    let _ = std::fs::remove_file(record.path());
                    let _ = std::fs::remove_dir_all(&signed);
                }
            }
        }
    }

    /// The file called `named`, dropped `at`, judged by its signatures in
    /// `signed`: taken once, in time or late, or taken twice. Whether any
    /// node signed it.
    fn by_signatures(&mut self, signed: &Path, named: &str, at: SystemTime) -> bool {
        let mut winners: Vec<(String, Option<SystemTime>)> = std::fs::read_dir(signed)
            .map_or_default(|read| {
                read.flatten()
                    .map(|one| {
                        (
                            one.file_name().to_string_lossy().into_owned(),
                            written(&one),
                        )
                    })
                    .collect()
            });
        if winners.is_empty() {
            return false;
        }
        winners.sort();
        let first = winners.iter().filter_map(|(_, when)| *when).min();
        let took = first.map_or_default(|first| first.duration_since(at).unwrap_or_default());
        self.slowest = self.slowest.max(took);
        match winners.as_mut_slice() {
            [(one, _)] => {
                *self.by_node.entry(std::mem::take(one)).or_default() += 1;
                if took > GRACE {
                    self.late.push((named.to_string(), took));
                }
            }
            _ => self.twice.push((
                named.to_string(),
                winners.into_iter().map(|(node, _)| node).collect(),
            )),
        }
        true
    }

    /// Whether every file judged was taken once.
    #[must_use]
    pub fn held(&self) -> bool {
        self.twice.is_empty() && self.never.is_empty()
    }

    /// Whether every file judged was taken once in its grace, and none is
    /// past it untaken.
    #[must_use]
    pub fn in_time(&self) -> bool {
        self.held() && self.late.is_empty() && self.waiting.is_empty()
    }

    /// The judgment in words.
    #[must_use]
    pub fn words(&self) -> String {
        let split: Vec<String> = self
            .by_node
            .iter()
            .map(|(node, files)| format!("{node} {files}"))
            .collect();
        let split = if split.is_empty() {
            "none yet".to_string()
        } else {
            split.join(", ")
        };
        let mut said = Vec::new();
        if !self.twice.is_empty() {
            let twice: Vec<String> = self
                .twice
                .iter()
                .map(|(file, by)| format!("{file} by {}", by.join(" and ")))
                .collect();
            said.push(format!(
                "{} taken twice: {}",
                self.twice.len(),
                listed(&twice)
            ));
        }
        if !self.never.is_empty() {
            said.push(format!(
                "{} never taken: {}",
                self.never.len(),
                listed(&self.never)
            ));
        }
        if !self.held() {
            return format!(
                "{} of {} files; once each: {split}",
                said.join("; "),
                self.files
            );
        }
        if !self.late.is_empty() {
            let late: Vec<&str> = self.late.iter().map(|(file, _)| file.as_str()).collect();
            let latest = self
                .late
                .iter()
                .map(|(_, took)| *took)
                .max()
                .unwrap_or_default();
            said.push(format!(
                "{} taken late, the latest {} after its drop: {}",
                self.late.len(),
                seconds(latest),
                listed(&late)
            ));
        }
        if !self.waiting.is_empty() {
            said.push(format!(
                "{} not taken {} after the drop: {}",
                self.waiting.len(),
                seconds(GRACE),
                listed(&self.waiting)
            ));
        }
        let slowest = if self.files == 0 {
            String::new()
        } else {
            format!(
                ", the slowest taken {} after its drop",
                seconds(self.slowest)
            )
        };
        let mut words = format!(
            "every file taken by exactly one receiving node: {} files, {split}{slowest}",
            self.files
        );
        for one in said {
            words.push_str("; ");
            words.push_str(&one);
        }
        words
    }

    /// The judgment as the record at `<root>/drop-box/<protocol>`: Fine
    /// while every file was taken once in its grace, Stressed where one was
    /// taken late or waits past it, Done where one was not taken once.
    #[must_use]
    pub fn record(&self, root: &str, protocol: &str, now: i64) -> HealthRecord {
        let (health, severity) = if !self.held() {
            (Health::Done, 80)
        } else if self.in_time() {
            (Health::Fine, 0)
        } else {
            (Health::Stressed, 40)
        };
        HealthRecord {
            scope: format!("{root}/drop-box/{protocol}"),
            health,
            severity,
            evidence: self.words(),
            observed_unix_nanos: now,
        }
    }
}

/// When the record `entry` was last written, where the system says.
fn written(entry: &std::fs::DirEntry) -> Option<SystemTime> {
    entry.metadata().and_then(|meta| meta.modified()).ok()
}

/// `took` in seconds, to a tenth.
fn seconds(took: Duration) -> String {
    format!("{:.1} s", took.as_secs_f64())
}

/// `files`, the first [`NAMED`] of them, and how many more.
fn listed<S: Borrow<str>>(files: &[S]) -> String {
    let shown = files.get(..NAMED).unwrap_or(files).join(", ");
    match files.len().saturating_sub(NAMED) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::{declaring, scratch, test_cluster};

    #[test]
    fn a_file_taken_twice_or_never_is_named_in_words() {
        let cluster = test_cluster();
        let [first, second, ..] = declaring(&cluster, "sending")[..] else {
            panic!("the test cluster has two nodes of a kind at least");
        };
        let judged = Judged {
            files: 3,
            by_node: BTreeMap::from([(first.to_string(), 1)]),
            twice: vec![("a/1".to_string(), vec![first.into(), second.into()])],
            never: vec!["a/2".to_string()],
            ..Judged::default()
        };
        assert_eq!(
            judged.words(),
            format!(
                "1 taken twice: a/1 by {first} and {second}; 1 never taken: a/2 of 3 files; \
                 once each: {first} 1"
            )
        );
        let record = judged.record("r", "ftp", 1);
        assert_eq!(record.health, Health::Done);
        assert_eq!(record.scope, "r/drop-box/ftp");
        let none = Judged::default();
        assert_eq!(none.record("r", "sftp", 1).health, Health::Fine);
    }

    /// A file a node signed after its grace is taken late, said with how
    /// late, never never taken; one nobody signed waits until the longest
    /// wait is over and is then never taken; and no signature is left.
    #[test]
    fn a_file_taken_after_its_grace_is_late_and_one_never_taken_waits_its_longest() {
        let cluster = test_cluster();
        let [node, ..] = declaring(&cluster, "receiving")[..] else {
            panic!("the test cluster has a receiving node");
        };
        let shared = scratch("drop-box-judged");
        let drop_box = DropBox::at(&shared);
        let parties = Parties::configured();
        let party = parties.names()[0];
        let record = drop_box.dropped("file", party);
        std::fs::create_dir_all(&record).expect("dropped");
        for file in ["late.txt", "lying.txt"] {
            std::fs::write(record.join(file), b"").expect("recorded");
        }
        let signed = drop_box.won("file", party, "late.txt");
        std::fs::create_dir_all(&signed).expect("won");
        std::fs::write(signed.join(node), b"").expect("signed");
        let dropped = written_at(&record.join("late.txt"));
        // The records' times as a run of slow takes leaves them: the drop
        // first, the signature fourteen seconds on.
        let at = dropped - Duration::from_secs(14);
        set_written(&record.join("late.txt"), at);
        set_written(&record.join("lying.txt"), at);

        let mut judged = Judged::default();
        judged.judge(&drop_box, "file", parties, dropped);
        assert_eq!(judged.files, 1, "{}", judged.words());
        assert!(judged.held() && !judged.in_time(), "{}", judged.words());
        assert_eq!(judged.waiting, vec![format!("{party}/lying.txt")]);
        let words = judged.words();
        let late = format!("1 taken late, the latest 14.0 s after its drop: {party}/late.txt");
        let lying = format!("1 not taken 10.0 s after the drop: {party}/lying.txt");
        assert!(
            words.starts_with("every file taken by exactly one receiving node: ")
                && words.contains(&late)
                && words.contains(&lying),
            "{words}"
        );
        assert_eq!(judged.record("r", "file", 1).health, Health::Stressed);
        assert!(
            !std::fs::exists(&signed).expect("the drop box should read"),
            "a judged file's signature goes with its record"
        );

        judged.judge(&drop_box, "file", parties, at + LONGEST);
        assert_eq!(judged.never, vec![format!("{party}/lying.txt")]);
        assert!(judged.waiting.is_empty() && !judged.held());
        assert_eq!(judged.record("r", "file", 1).health, Health::Done);
    }

    fn written_at(path: &Path) -> SystemTime {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .expect("a time")
    }

    fn set_written(path: &Path, at: SystemTime) {
        std::fs::File::options()
            .write(true)
            .open(path)
            .and_then(|file| file.set_modified(at))
            .expect("set");
    }
}
