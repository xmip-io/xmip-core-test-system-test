//! Preserve the stopped run by rename. It contains test credentials and
//! payloads, so it stays in a private directory outside the cluster scratch tree.
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::carried::Carried;

pub(super) fn retain(base: &Path, carried: Option<&Carried>) {
    if let Err(error) = fs::write(
        base.join(KEEP),
        b"Preserve failed roll before reusing this directory",
    ) {
        eprintln!("Cannot mark failed run: {error}");
    }
    let folder = match file::temporary::retained("failed-roll") {
        Ok(folder) => folder,
        Err(error) => {
            eprintln!(
                "Cannot archive run ({error}). Preserve {} before restarting.",
                base.display()
            );
            return;
        }
    };
    if let Err(error) = archive(base, &folder) {
        eprintln!(
            "Cannot move run ({error}). Preserve {} before restarting.",
            base.display()
        );
    }
    eprintln!(
        "Private test evidence (remove after review): {}",
        folder.display()
    );
    if let Some(files) = carried {
        let written = File::create(folder.join("pending.toml")).and_then(|file| {
            let mut out = BufWriter::new(file);
            files.pending_evidence(&mut out)?;
            out.flush()
        });
        if let Err(error) = written {
            eprintln!("Could not finish the pending delivery list: {error}");
        }
    }
}

pub(super) const KEEP: &str = ".keep-failed-roll";

fn archive(base: &Path, folder: &Path) -> std::io::Result<()> {
    fs::rename(base, folder.join("run"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rerunning_cannot_overwrite_the_failed_ledger() {
        let scratch = file::temporary::Folder::new("archive-test");
        let base = scratch.join("cluster");
        let saved = scratch.join("saved");
        let ledger = Path::new("served/store/data/storage");
        fs::create_dir_all(base.join(ledger)).expect("store");
        fs::create_dir(&saved).expect("archive");
        fs::write(base.join(ledger).join("log"), b"accepted").expect("ledger");
        archive(&base, &saved).expect("move");
        fs::create_dir(&base).expect("next run");
        assert_eq!(
            fs::read(saved.join("run").join(ledger).join("log")).expect("saved"),
            b"accepted"
        );
    }
}
