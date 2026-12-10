//! A Send Port's folder made unwritable to the account the run runs as, and
//! writable again: what the fault every fifty seconds strikes a run as
//! local processes with, as a machine's firewall meets a connect (ADR-0028,
//! amendment 2026-12-08: *And now you have an illusory firewall, for the
//! firewall report*). The node's write into it is refused by the operating
//! system, which its transport counts refused and its Send Port tries again
//! after its backoff (`crate::carried`).
//!
//! On Windows an entry denying everyone, `*S-1-1-0`, the folder's writes —
//! adding a file and adding a folder, `(WD,AD)` — through `icacls.exe`, as
//! `xmip-service` gives an account its folders; never `(W)`, whose
//! synchronize right would stop the far end listing the folder too. On Linux
//! and macOS mode 0555. Made writable again — the entry removed, the mode it
//! had restored — as the strike ends and as the roll ends; and, where the
//! roll was stopped before it could, by `xmip-system-test-roll --writable
//! <cluster>`, which `Stop-XmipTest` asks, and as the cluster's next roll
//! starts. Each strike is recorded beside the run while it holds,
//! [`RECORD`], so whoever comes after knows what to give back.

use std::path::{Path, PathBuf};

use crate::Error;

/// The record of a strike that holds, beneath the run's directory.
pub const RECORD: &str = "unwritable.toml";

/// A folder made unwritable, writable again as this is dropped.
#[derive(Debug)]
pub struct Unwritable {
    folder: PathBuf,
    record: PathBuf,
    mode: u32,
}

impl Unwritable {
    /// `folder` made unwritable, recorded at `record` while it is; what an
    /// earlier strike recorded there given back first.
    ///
    /// # Errors
    /// REFUSED, in the system's words, where the folder cannot be read,
    /// shut or recorded; shut and not recorded, it is given back at once.
    pub fn made(folder: &Path, record: &Path) -> Result<Self, Error> {
        lifted(record)?;
        let mode = shut(folder)?;
        let struck = Self {
            folder: folder.to_path_buf(),
            record: record.to_path_buf(),
            mode,
        };
        let mut table = toml::Table::new();
        let path = folder.display().to_string();
        table.insert("folder".to_owned(), toml::Value::String(path));
        table.insert("mode".to_owned(), toml::Value::Integer(i64::from(mode)));
        let text = toml::to_string(&table).map_err(|error| refused(record, &error))?;
        std::fs::write(record, text).map_err(|error| refused(record, &error))?;
        Ok(struck)
    }

    /// The folder it holds.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

impl Drop for Unwritable {
    fn drop(&mut self) {
        if opened(&self.folder, self.mode).is_ok() {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "a record left behind is given back by the next to read it, as one a \
                          stopped roll left is"
            )]
            let _ = std::fs::remove_file(&self.record);
        }
    }
}

/// REFUSED, saying `why` of `at`: every refusal of a strike, in the
/// system's words.
fn refused(at: &Path, why: &dyn std::fmt::Display) -> Error {
    Error::refused(format!("REFUSED: {}: {why}", at.display()))
}

/// What the strike recorded at `record` left unwritable, made writable
/// again and the record taken away: the folder, or none where nothing is
/// recorded.
///
/// # Errors
/// REFUSED, in the system's words, where the record does not read or the
/// folder cannot be given back; the record is kept for the next to try.
pub fn lifted(record: &Path) -> Result<Option<PathBuf>, Error> {
    let Ok(text) = std::fs::read_to_string(record) else {
        return Ok(None);
    };
    let table: toml::Table = text.parse().map_err(|error| refused(record, &error))?;
    let folder = table
        .get("folder")
        .and_then(toml::Value::as_str)
        .map(PathBuf::from)
        .ok_or_else(|| refused(record, &"it names no folder"))?;
    let mode = table
        .get("mode")
        .and_then(toml::Value::as_integer)
        .and_then(|mode| u32::try_from(mode).ok())
        .ok_or_else(|| refused(record, &"it names no mode"))?;
    opened(&folder, mode)?;
    std::fs::remove_file(record).map_err(|error| refused(record, &error))?;
    Ok(Some(folder))
}

/// `folder` shut to every write, and the mode it had: none on Windows,
/// where an entry of its own is added and taken away.
#[cfg(unix)]
fn shut(folder: &Path) -> Result<u32, Error> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(folder)
        .map_err(|error| refused(folder, &error))?
        .permissions()
        .mode()
        & 0o7777;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o555))
        .map_err(|error| refused(folder, &error))?;
    Ok(mode)
}

/// `folder` given back the `mode` it had.
#[cfg(unix)]
fn opened(folder: &Path, mode: u32) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(refused(folder, &error)),
        _ => Ok(()),
    }
}

#[cfg(windows)]
fn shut(folder: &Path) -> Result<u32, Error> {
    std::fs::metadata(folder).map_err(|error| refused(folder, &error))?;
    icacls(folder, &["/deny", "*S-1-1-0:(WD,AD)"])?;
    Ok(0)
}

#[cfg(windows)]
fn opened(folder: &Path, _: u32) -> Result<(), Error> {
    if !folder.exists() {
        return Ok(());
    }
    icacls(folder, &["/remove:d", "*S-1-1-0"])
}

/// `icacls.exe <folder> <arguments>`, refused in its words.
#[cfg(windows)]
fn icacls(folder: &Path, arguments: &[&str]) -> Result<(), Error> {
    let ran = std::process::Command::new("icacls.exe")
        .arg(folder)
        .args(arguments)
        .output()
        .map_err(|error| Error::refused(format!("REFUSED: icacls.exe: {error}")))?;
    if ran.status.success() {
        return Ok(());
    }
    Err(Error::refused(format!(
        "REFUSED: icacls.exe {} {}: {}",
        folder.display(),
        arguments.join(" "),
        String::from_utf8_lossy(&ran.stdout).trim()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::scratch;

    /// Whether a file can be written into `folder` now.
    fn writes(folder: &Path) -> bool {
        let file = folder.join("probe.edi");
        let written = std::fs::File::create_new(&file).is_ok();
        #[expect(
            clippy::let_underscore_must_use,
            reason = "a probe refused leaves no file; one written is taken away at best"
        )]
        let _ = std::fs::remove_file(&file);
        written
    }

    /// Unwritable while it holds, recorded beside the run; writable again
    /// and the record gone as it is dropped.
    #[test]
    fn a_struck_folder_refuses_a_write_and_takes_one_again_once_given_back() {
        let base = scratch("unwritable");
        let folder = base.join("out").join("sales-orders-to-erp");
        std::fs::create_dir_all(&folder).expect("the Send Port's folder");
        let record = base.join(RECORD);
        assert!(writes(&folder), "writable before");
        let struck = Unwritable::made(&folder, &record).expect("made unwritable");
        assert_eq!(struck.folder(), folder);
        let refused = std::fs::File::create_new(folder.join("refused.edi"))
            .expect_err("refused while struck");
        assert_eq!(refused.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(record.is_file(), "recorded while it holds");
        drop(struck);
        assert!(writes(&folder), "writable again");
        assert!(!record.exists(), "the record taken away");
    }

    /// A strike a stopped roll left is given back from its record alone,
    /// as the next roll starts or `--writable` asks.
    #[test]
    #[expect(
        clippy::mem_forget,
        reason = "a roll stopped mid-strike never drops its strike: the test leaves it so"
    )]
    fn a_strike_left_behind_is_given_back_from_its_record() {
        let base = scratch("unwritable-left");
        let folder = base.join("out").join("invoices-to-party-a");
        std::fs::create_dir_all(&folder).expect("the Send Port's folder");
        let record = base.join(RECORD);
        // As a roll stopped mid-strike leaves it: shut and recorded.
        std::mem::forget(Unwritable::made(&folder, &record).expect("made unwritable"));
        assert!(!writes(&folder), "left unwritable");
        assert_eq!(lifted(&record).expect("given back"), Some(folder.clone()));
        assert!(writes(&folder), "writable again");
        assert_eq!(lifted(&record).expect("nothing recorded"), None);
    }
}
