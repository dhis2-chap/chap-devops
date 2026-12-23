//! chap-core's datasets in a restore: the volume that holds their files, put
//! back with the database that names them.

use super::RestoreReport;
use crate::backup::{self, Stage};
use crate::error::Result;
use crate::project::Project;
use std::path::Path;

/// Empty chap-core's `datasets` volume and fill it from the archive, so it
/// holds the files of the datasets in the restored database and nothing else.
///
/// An archive with no datasets leaves the volume as it is: the files in it can
/// be the only copy. The tar carries the numeric owner of each file, so there
/// is no chown step.
pub(super) fn restore_datasets(
    project: &Project,
    archive: &Path,
    stage: &Stage,
    report: &mut RestoreReport,
) -> Result<()> {
    let set = report
        .plan
        .manifest
        .database
        .as_ref()
        .and_then(|db| db.datasets.clone());
    let Some(set) = set.filter(|_| report.plan.datasets) else {
        let stored = crate::chapcore::datasets::stored_folders(project).unwrap_or_default();
        report.warnings.extend(not_in_archive(stored.len()));
        return Ok(());
    };
    let Some(prefix) = project.compose_project_name() else {
        return Err(anyhow::anyhow!(
            "`compose_project` is empty in `.chap-devops/project.yaml`, so the {} volume cannot \
             be named; set it to the name the deployment runs under",
            set.volume
        ));
    };
    let volume = format!("{prefix}_{}", set.volume);
    report.half_done = Some(format!(
        "{volume} can be without the files of some datasets"
    ));
    let tar = stage.path(&set.path)?;
    backup::tar_extract_member_to(archive, &set.path, &tar)?;
    // A deployment that never started has no volume yet, and the one that
    // `docker run` would make has no compose labels.
    backup::ensure_volume(&prefix, &set.volume)?;
    super::go_on()?;
    let piped = backup::write_volume(&volume, &tar)?;
    if piped.code != 0 {
        return Err(anyhow::anyhow!(
            "restoring the datasets into {volume} failed (exit {}): {}",
            piped.code,
            backup::first_line(&piped.stderr)
        ));
    }
    report.half_done = None;
    report.datasets = true;
    Ok(())
}

/// The warning for a database that names files which the archive does not
/// hold: an older chap-devops made it.
pub(super) fn not_in_archive(stored: usize) -> Option<String> {
    (stored > 0).then(|| {
        format!(
            "the archive has {stored} datasets without their files, because an older chap-devops \
             made it; chap-core can read them only when its `{}` volume still has the files",
            crate::compose::DATASETS_VOLUME
        )
    })
}
