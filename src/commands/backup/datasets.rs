//! chap-core's datasets in a backup: the volume that holds their files, and
//! the check that each dataset in the database has them.
//!
//! A chap-core that stores datasets as files writes each one to a folder in
//! the `datasets` volume, and its database row names that folder. The files
//! never change after that, and a row is written after its files. So only a
//! delete between the snapshot of the dump and the read of the volume can take
//! the files of a row that the dump holds. `chap` and `worker` are held still
//! from before the snapshot until the volume is read, and not for the rest of
//! the dump, which can take much longer.

use super::capture::{Omit, check_postgres, dump_database, long_pause_warning};
use super::quiesce::{Quiesce, Running};
use crate::backup::{self, DATASETS_MEMBER, DB_MEMBER, ManifestDatabase, ManifestDatasets, Stage};
use crate::compose::{API_SERVICE, DATASETS_DATA_DIR, DATASETS_VOLUME, WORKER_SERVICE};
use crate::docker;
use crate::error::Result;
use crate::project::Project;
use std::time::Duration;

/// How often to look whether the dump has started to write.
const DUMP_POLL: Duration = Duration::from_millis(50);

/// The database dump, with chap-core's `datasets` volume when there is one.
pub(super) fn capture_database(
    project: &Project,
    stage: &Stage,
    running: &mut Running,
) -> Result<ManifestDatabase> {
    check_postgres(running)?;
    let volume = project.prefixed_volume(DATASETS_VOLUME);
    let found = match &volume {
        Some(volume) => docker::volume_found(volume).ok_or_else(|| {
            anyhow::anyhow!(
                "docker did not say whether the volume {volume} exists, so nothing was written; \
                 run the backup again, or pass `--no-db`"
            )
        })?,
        None => false,
    };
    let Some(volume) = volume.filter(|_| found) else {
        let dumped = dump_database(project, stage, false)?;
        if let Some(warning) = missing_warning(&stored_folders(project)?, &[]) {
            running.warn(warning);
        }
        return Ok(dumped);
    };

    let mut held = Vec::new();
    for service in [API_SERVICE, WORKER_SERVICE] {
        let up = running
            .has(service)
            .map_err(|why| anyhow::anyhow!("the datasets cannot be read: {why}"))?;
        if up && service == API_SERVICE {
            // The API is the one that stops answering, so the warning names it.
            if let Some(warning) = long_pause_warning(service, &volume, Omit::Database) {
                running.warn(warning);
            }
        }
        held.push((service, Quiesce::hold(running, service, up)));
    }

    let dump = stage.path(DB_MEMBER)?;
    let tar = stage.path(DATASETS_MEMBER)?;
    let (dumped, folders, read, notes) = std::thread::scope(|scope| {
        let dumping = scope.spawn(|| dump_database(project, stage, true));
        // pg_dump writes its first bytes after it took its snapshot and its
        // locks, so from then on nothing changes what the dump holds.
        while !dumping.is_finished() && backup::file_size(&dump) == 0 {
            std::thread::sleep(DUMP_POLL);
        }
        let folders = stored_folders(project);
        let read = backup::read_volume(&volume, &tar);
        let notes: Vec<String> = held
            .iter_mut()
            .filter_map(|(service, quiesce)| {
                Some(format!("{service} {}", quiesce.let_go(running)?))
            })
            .collect();
        let dumped = dumping
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("the dump of the database stopped")));
        (dumped, folders, read, notes)
    });
    let mut dumped = dumped?;
    let read = read?;
    if read.code != 0 {
        return Err(anyhow::anyhow!(
            "reading {volume} failed (exit {}): {}; nothing was written; fix what stopped the \
             read, or pass `--no-db` to leave out the database and its datasets",
            read.code,
            backup::first_line(&read.stderr)
        ));
    }
    let folders = folders?;
    if !folders.is_empty()
        && let Some(warning) = missing_warning(&folders, &backup::volume_folders(&tar)?)
    {
        running.warn(warning);
    }
    dumped.datasets = Some(ManifestDatasets {
        path: DATASETS_MEMBER.to_string(),
        volume: DATASETS_VOLUME.to_string(),
        data_dir: DATASETS_DATA_DIR.to_string(),
        size_bytes: backup::file_size(&tar),
        quiesce: (!notes.is_empty()).then(|| notes.join(", ")),
    });
    Ok(dumped)
}

/// The folder of each dataset that chap-core stores as files.
fn stored_folders(project: &Project) -> Result<Vec<String>> {
    crate::chapcore::datasets::stored_folders(project).map_err(|why| {
        anyhow::anyhow!(
            "the datasets in the database could not be listed: {why}; nothing was written; run \
             the backup again, or pass `--no-db`"
        )
    })
}

/// The warning for datasets whose files the backup does not hold, because
/// they are not in the volume.
pub(super) fn missing_warning(stored: &[String], folders: &[String]) -> Option<String> {
    let missing = stored.iter().filter(|name| !folders.contains(name)).count();
    (missing > 0).then(|| {
        format!(
            "{missing} of {} datasets have no files in chap-core's `{DATASETS_VOLUME}` volume, so \
             the backup has none for them, and chap-core cannot read them; \
             `chap-devops logs chap` names them",
            stored.len()
        )
    })
}
