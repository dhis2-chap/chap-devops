//! Step 2: the project files back, and the compose files re-rendered from
//! the `.chap-devops/` that arrived with them.

use super::RestoreReport;
use crate::backup::{self, ENV_BACKUP_FILE, FILES_MEMBER, RestorePlan, Stage};
use crate::cli::RestoreArgs;
use crate::commands::Ctx;
use crate::components::{COMPONENTS_FILE, Component};
use crate::compose::sync;
use crate::error::Result;
use crate::project::{
    CHAP_DEVOPS_DIR, ENV_FILE, MANUAL_MODELS_FILE, MODELS_FILE, PROJECT_FILE, Project,
};
use std::path::{Path, PathBuf};

/// Unpack `files/` into the stage, and make sure that every file of the plan
/// is in it as a plain file.
///
/// Before any service stops or any file lands: a link in the archive is
/// refused whole, and so is an archive without a file its manifest lists. The
/// unpacked files are looked at and not the names `tar -t` prints, because tar
/// prints a name such as `bål.csv` in a form of its own.
pub(super) fn unpack_files(archive: &Path, stage: &Stage, plan: &RestorePlan) -> Result<PathBuf> {
    let unpacked = stage.dir.join("unpacked");
    let from = unpacked.join(FILES_MEMBER);
    backup::tar_extract_into(archive, &unpacked, &[FILES_MEMBER.to_string()])
        .and_then(|()| {
            plan.files
                .iter()
                .try_for_each(|rel| backup::check_unpacked_file(&from, rel, archive))
        })
        .map_err(|e| e.context("the restore did not start, and nothing was changed"))?;
    Ok(from)
}

/// Copy the unpacked files in `from` over the project directory, then
/// re-render the compose files from the `.chap-devops/` that just arrived.
///
/// Returns the deployment as it now is, which is what every later step has to
/// work from: the `-f` list, the enabled components and the database
/// credentials all just changed under this process.
pub(super) fn restore_files(
    ctx: &Ctx,
    project: &Project,
    from: &Path,
    args: &RestoreArgs,
    report: &mut RestoreReport,
) -> Result<Project> {
    // The operator's secrets are the one thing here that cannot be rebuilt, so
    // a different .env is kept beside the new one rather than dropped.
    let current = read_env(&project.dir.join(ENV_FILE))?;
    let incoming = read_env(&from.join(ENV_FILE))?;
    if let Some(body) = &current
        && backup::keep_env_copy(Some(body), incoming.as_deref())
    {
        report.env_backup = Some(keep_env(&project.dir, body)?);
    }

    // The name this deployment runs under is written into the arriving
    // `project.yaml` before any file lands, so a restore that stops part-way
    // never leaves this directory pointed at the archive's containers and
    // volumes. See the longer note below.
    let archived_name = std::fs::read_to_string(from.join(CHAP_DEVOPS_DIR).join(PROJECT_FILE))
        .ok()
        .and_then(|body| backup::archived_compose_project(&body));
    stage_identity(from, &project.state.compose_project, args.adopt_identity)?;

    // A database's credentials live in its volume as well as in `.env`, and a
    // restore that keeps the volume has to keep the `.env` half with it:
    // `pg_restore` puts the archive's rows into this deployment's `postgres`,
    // whose role still has this deployment's password. Only a volume the
    // restore replaces wholesale - a component tar, or all of them under
    // `--adopt-identity`, which points this directory at the archive's
    // volumes - takes the archive's credentials.
    //
    // The DHIS2 database arrives as a dump, loaded into this deployment's own
    // role, so its password stays this deployment's. Its rows were encrypted
    // with the archive's key, so `DHIS2_ENCRYPTION_PASSWORD` comes from the
    // archive.
    let adopting = args.adopt_identity
        && archived_identity_differs(&project.state.compose_project, &report.plan);
    let dhis2_db = dhis2_db_restore(&report.plan);
    if let (Some(current), Some(_)) = (&current, &incoming) {
        let mut kept = Vec::new();
        if !adopting {
            kept.extend_from_slice(backup::CHAP_DB_CREDENTIALS);
            // Only for a volume that is here. Without one, the archive's values are
            // the ones that the new volume gets.
            if volume_is_here(
                project,
                crate::compose::render::DHIS2_DB_VOLUME,
                Component::Dhis2,
            ) {
                kept.extend_from_slice(dhis2_credentials_kept(dhis2_db));
            }
            let store = crate::compose::render::S3_VOLUME;
            if !report.plan.components.iter().any(|c| c.volume == store)
                && volume_is_here(project, store, Component::S3)
            {
                kept.extend_from_slice(backup::S3_CREDENTIALS);
            }
        }
        // In the stage and before the first copy: a restore that stops
        // part-way is run again, and that run reads the credentials to keep
        // from the `.env` that is here then.
        let env = from.join(ENV_FILE);
        let staged_env = std::fs::read_to_string(&env)
            .map_err(|e| anyhow::anyhow!("reading {}: {e}", env.display()))?;
        let (body, moved) =
            backup::keep_credentials(&staged_env, &String::from_utf8_lossy(current), &kept);
        if !moved.is_empty() {
            crate::dotenv::write(&env, &body)?;
            report.kept_credentials = moved;
        }
    }
    // The record of what `dhis2_db` was created from follows the volume, as its
    // credentials do.
    if !adopting && dhis2_db == Dhis2DbRestore::None {
        stage_dhis2_record(from, &project.state.components.dhis2)?;
    }

    report.half_done = Some("the deployment files may be incomplete".to_string());
    for rel in &report.plan.files {
        backup::copy_file(from, &project.dir, rel)?;
        report.files.push(rel.clone());
    }
    // Copied with the mode it had in the archive; closed to its owner again.
    crate::dotenv::protect(&project.dir.join(ENV_FILE));
    for rel in &report.plan.removes {
        let path = backup::join_relative(&project.dir, rel);
        std::fs::remove_file(&path)
            .map_err(|e| anyhow::anyhow!("removing {}: {e}", path.display()))?;
        report.removed_state.push(rel.clone());
    }

    // The compose files in the archive are artifacts; re-rendering them from
    // the restored .chap-devops/ is what makes the deployment consistent again.
    let mut restored = Project::load(&project.dir)?;

    // The `project.yaml` that just arrived carries the compose project name of
    // the deployment the backup was taken from, and that name is the one thing
    // in it this deployment must not adopt: it is what every container and
    // named volume here is prefixed with, so taking it over would point this
    // deployment at the other one's volumes and abandon its own. Everything
    // else in the file is the archive's to restore, the API port included -
    // the `.env` beside it sets that too, and the two have to agree.
    let archived = archived_name.unwrap_or_default();
    restored.state.compose_project = identity(
        &project.state.compose_project,
        &archived,
        args.adopt_identity,
    );
    // A takeover of another name is recorded, so `chap-devops doctor` knows why
    // the volumes are older than this directory.
    let takes_over =
        !archived.trim().is_empty() && archived.trim() != project.state.compose_project.trim();
    match (args.adopt_identity, takes_over) {
        (true, true) => restored.state.adopted_identity = true,
        (false, _) => restored.state.adopted_identity = false,
        (true, false) => {}
    }
    // A takeover is said once, by the closing lines of the restore.
    if args.adopt_identity && archived.trim().is_empty() {
        report.warnings.push(
            "--adopt-identity was passed, but the archive records no compose project \
             name; this deployment keeps its own"
                .to_string(),
        );
    }

    let registry = crate::commands::registry_for(ctx, Some(&restored))?;
    let sync_report = sync(&mut restored, &registry, false)?;
    report.warnings.extend(sync_report.warnings);
    report.half_done = None;
    Ok(restored)
}

/// The bytes of a `.env`, or `None` when there is none. One that cannot be
/// read is an error: it would be replaced with no copy.
fn read_env(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(body) => Ok(Some(body)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(anyhow::anyhow!("reading {}: {e}", path.display())),
    }
}

/// Keep `body`, the `.env` that is about to be replaced, as
/// [`ENV_BACKUP_FILE`]. See [`crate::dotenv::keep_copy`].
fn keep_env(dir: &Path, body: &[u8]) -> Result<String> {
    crate::dotenv::keep_copy(dir, ENV_BACKUP_FILE, body)
}

/// The `.chap-devops/` state files a deployment may or may not have: each one read
/// as empty when it is missing. `project.yaml` is not among them; every
/// deployment has one, and so does every archive.
pub(super) const OPTIONAL_STATE: &[&str] = &[MODELS_FILE, MANUAL_MODELS_FILE, COMPONENTS_FILE];

/// The optional state files in `dir` that the restored files do not include,
/// which the restore removes.
///
/// A file a backup does not carry is one the deployment it came from did not
/// have - its models, its own model definitions or its components were simply
/// the defaults. Restoring that deployment means having none here either: a
/// `models-manual.yaml` left over from this deployment would keep definitions
/// the archive never had, beside the archive's `models.yaml`.
pub(super) fn state_not_in(dir: &Path, restored: &[String]) -> Vec<String> {
    OPTIONAL_STATE
        .iter()
        .map(|name| format!("{CHAP_DEVOPS_DIR}/{name}"))
        .filter(|rel| !restored.contains(rel) && backup::join_relative(dir, rel).is_file())
        .collect()
}

/// Whether the archive was taken under a compose project name other than this
/// deployment's, which is what `--adopt-identity` then switches to.
fn archived_identity_differs(current: &str, plan: &RestorePlan) -> bool {
    plan.archived_compose_project
        .as_deref()
        .map(str::trim)
        .is_some_and(|archived| !archived.is_empty() && archived != current)
}

/// The compose project name a restore leaves this deployment with: the
/// archive's under `--adopt-identity` when it records one, this deployment's
/// own otherwise.
fn identity(destination: &str, archived: &str, adopt: bool) -> String {
    let name = backup::restored_compose_project(destination, archived, adopt);
    match name.is_empty() {
        true => destination.trim().to_string(),
        false => name,
    }
}

/// Write [`identity`] into the staged `.chap-devops/project.yaml` under `from`,
/// leaving every other key as the archive has it. Plain YAML, because the
/// file may come from a chap-devops that writes fields this one does not know.
fn stage_identity(from: &Path, destination: &str, adopt: bool) -> Result<()> {
    let path = from.join(CHAP_DEVOPS_DIR).join(PROJECT_FILE);
    let Ok(body) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    let archived = backup::archived_compose_project(&body).unwrap_or_default();
    let name = identity(destination, &archived, adopt);
    if name.is_empty() || name == archived {
        return Ok(());
    }
    let mut value: yaml_serde::Value = yaml_serde::from_str(&body)
        .map_err(|e| anyhow::anyhow!("reading the archived {}: {e}", path.display()))?;
    let Some(map) = value.as_mapping_mut() else {
        return Ok(());
    };
    map.insert("compose_project".into(), name.into());
    write_staged(&path, &body, &value)
}

/// Write this deployment's record of its DHIS2 database into the staged
/// `components.yaml`. An archive without that file has no DHIS2.
fn stage_dhis2_record(from: &Path, ours: &crate::components::Dhis2Component) -> Result<()> {
    let path = from.join(CHAP_DEVOPS_DIR).join(COMPONENTS_FILE);
    let Ok(body) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    let mut value: yaml_serde::Value = yaml_serde::from_str(&body)
        .map_err(|e| anyhow::anyhow!("reading the archived {}: {e}", path.display()))?;
    let Some(dhis2) = value.get_mut("dhis2").and_then(|v| v.as_mapping_mut()) else {
        return Ok(());
    };
    match &ours.database {
        Some(record) => dhis2.insert("database".into(), yaml_serde::to_value(record)?),
        None => dhis2.remove("database"),
    };
    write_staged(&path, &body, &value)
}

/// Write `value` to a staged state file with the header lines of `body`.
fn write_staged(path: &Path, body: &str, value: &yaml_serde::Value) -> Result<()> {
    let header = body
        .lines()
        .take_while(|line| line.starts_with('#'))
        .map(|line| format!("{line}\n"))
        .collect::<String>();
    std::fs::write(path, format!("{header}{}", yaml_serde::to_string(value)?))
        .map_err(|e| anyhow::anyhow!("writing {}: {e}", path.display()))
}

#[cfg(test)]
mod tests;

/// Whether this deployment has the named volume. A docker that does not answer
/// has not said so: then the volume of an enabled component counts as here.
fn volume_is_here(project: &Project, volume: &str, component: Component) -> bool {
    project
        .prefixed_volume(volume)
        .and_then(|name| crate::docker::volume_found(&name))
        .unwrap_or_else(|| project.state.components.is_enabled(component))
}

/// How a restore brings the DHIS2 database back, from its plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dhis2DbRestore {
    /// The archive has no DHIS2 database, or the restore leaves it out.
    None,
    /// A `pg_dump`, loaded into this deployment's own database role.
    Dump,
    /// A tar of the `dhis2_db` volume, which replaces the volume whole.
    Volume,
}

fn dhis2_db_restore(plan: &backup::RestorePlan) -> Dhis2DbRestore {
    let volume = crate::compose::render::DHIS2_DB_VOLUME;
    if !plan.components.iter().any(|c| c.volume == volume) {
        return Dhis2DbRestore::None;
    }
    let dump = plan
        .manifest
        .components
        .iter()
        .find(|c| c.volume == volume)
        .and_then(|c| c.path.as_deref())
        .is_some_and(backup::is_dhis2_db_dump);
    match dump {
        true => Dhis2DbRestore::Dump,
        false => Dhis2DbRestore::Volume,
    }
}

/// The DHIS2 variables of `.env` that keep this deployment's value.
pub(super) fn dhis2_credentials_kept(restore: Dhis2DbRestore) -> &'static [&'static str] {
    match restore {
        Dhis2DbRestore::None => backup::DHIS2_DB_CREDENTIALS,
        Dhis2DbRestore::Dump => &["DHIS2_DB_PASSWORD"],
        Dhis2DbRestore::Volume => &[],
    }
}
