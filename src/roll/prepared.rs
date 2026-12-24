use std::path::PathBuf;

use crate::{Error, cluster_name, cluster_root, unwritable};

/// Prepare the explicitly named cluster's own working directory.
///
/// # Errors
/// No cluster was named, or an earlier run's send folder cannot be restored.
pub fn this_cluster() -> Result<(String, String, PathBuf), Error> {
    let Some(cluster) = cluster_name() else {
        return Err(Error::refused(
            "REFUSED: a roll is a cluster, named by its file; set XMIP_SYSTEM_TEST_CLUSTER to \
             the name the cluster's file declares, as Start-XmipTest does. A test spawns \
             nodes, never a cluster.",
        ));
    };
    let base = super::base(&cluster);
    if base
        .join(super::evidence::KEEP)
        .try_exists()
        .map_err(|error| Error::refused(error.to_string()))?
    {
        return Err(Error::refused(format!(
            "Preserve the failed run at {} before restarting",
            base.display()
        )));
    }
    unwritable::lifted(&base.join(unwritable::RECORD))?;
    #[expect(
        clippy::let_underscore_must_use,
        reason = "the next run writes its own working directory if nothing preceded it"
    )]
    let _ = std::fs::remove_dir_all(&base);
    Ok((cluster, cluster_root(), base))
}
