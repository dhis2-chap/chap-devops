//! What a restore will do, worked out from the manifest, the deployment and
//! what runs, and the checks on the archive before anything changes.

use super::files::state_not_in;
use crate::backup::{
    self, FILES_MEMBER, MANIFEST_MEMBER, Manifest, PlannedComponent, PlannedModel, RestorePlan,
};
use crate::cli::RestoreArgs;
use crate::error::Result;
use crate::project::{CHAP_DEVOPS_DIR, PROJECT_FILE, Project};
use std::collections::BTreeSet;
use std::path::Path;

/// The compose project name the archive was taken under, when its
/// `.chap-devops/project.yaml` recorded one.
///
/// Read out of the archive without unpacking it, because the plan says what
/// will happen to this deployment's identity before anything is touched.
pub(super) fn archived_identity(archive: &Path, manifest: &Manifest) -> Result<Option<String>> {
    let state = format!("{CHAP_DEVOPS_DIR}/{PROJECT_FILE}");
    if !manifest.files.contains(&state) {
        return Ok(None);
    }
    let body = backup::tar_read_member(archive, &format!("{FILES_MEMBER}/{state}"))?;
    Ok(backup::archived_compose_project(&body))
}

/// The manifest, read without unpacking the archive.
pub(super) fn read_manifest(archive: &Path) -> Result<Manifest> {
    let body = backup::tar_read_member(archive, MANIFEST_MEMBER).map_err(|e| {
        e.context(format!(
            "{} has no {MANIFEST_MEMBER}; is it a chap-devops backup?",
            archive.display()
        ))
    })?;
    backup::parse_manifest(&body, archive)
}

/// What this invocation would do, given what the archive holds and what is up.
pub(super) fn plan(
    project: &Project,
    archive: &Path,
    manifest: Manifest,
    up: &BTreeSet<String>,
    archived_identity: Option<String>,
    args: &RestoreArgs,
) -> RestorePlan {
    let want_files = !args.db_only;
    let want_db = !args.files_only && manifest.database.is_some();
    let datasets = want_db
        && manifest
            .database
            .as_ref()
            .is_some_and(|db| db.datasets.is_some());
    let want_models = !args.files_only && !args.db_only && !args.no_models;
    let want_components = !args.files_only && !args.db_only && !args.no_components;

    let files = if want_files {
        manifest.files.clone()
    } else {
        Vec::new()
    };
    let models: Vec<PlannedModel> = if want_models {
        manifest
            .captured_models()
            .map(|m| PlannedModel {
                service_id: m.service_id.clone(),
                data_dir: m.data_dir.clone(),
                volume: m.volume.clone(),
            })
            .collect()
    } else {
        Vec::new()
    };
    let components: Vec<PlannedComponent> = if want_components {
        manifest
            .captured_components()
            .map(|c| PlannedComponent {
                name: c.name.clone(),
                service: c.service.clone(),
                data_dir: c.data_dir.clone(),
                volume: c.volume.clone(),
                dump: c.path.as_deref().is_some_and(backup::is_dhis2_db_dump),
            })
            .collect()
    } else {
        Vec::new()
    };

    // Only what is actually up is stopped, and only what this run disturbs:
    // chap and worker hold the database open, each model and each component
    // holds its own volume.
    let mut stop: Vec<String> = Vec::new();
    if !args.files_only {
        for service in ["chap", "worker"] {
            if up.contains(service) {
                stop.push(service.to_string());
            }
        }
        for model in &models {
            if up.contains(&model.service_id) {
                stop.push(model.service_id.clone());
            }
        }
        for part in &components {
            if up.contains(&part.service) {
                stop.push(part.service.clone());
            }
        }
    }

    // The identity only comes into it when `.chap-devops/project.yaml` is one of the
    // files being written; without that nothing can change it.
    let archived_identity = archived_identity.filter(|_| {
        files
            .iter()
            .any(|rel| rel == &format!("{CHAP_DEVOPS_DIR}/{PROJECT_FILE}"))
    });
    let destination = project.compose_project_name().unwrap_or_default();
    let compose_project = backup::restored_compose_project(
        &destination,
        archived_identity.as_deref().unwrap_or(&destination),
        args.adopt_identity,
    );
    // A name of its own that this deployment gives up: nothing here names its
    // containers afterwards, so all of them stop.
    let leaves = (!destination.is_empty() && compose_project != destination).then_some(destination);
    if leaves.is_some() && !args.files_only {
        stop = up.iter().cloned().collect();
    }
    let removes = match files.is_empty() {
        true => Vec::new(),
        false => state_not_in(&project.dir, &files),
    };

    RestorePlan {
        archive: archive.to_path_buf(),
        project_dir: project.dir.clone(),
        files,
        removes,
        database: want_db,
        datasets,
        models,
        components,
        stop,
        start: !args.files_only && !args.no_start,
        files_only: args.files_only,
        compose_project,
        archived_compose_project: archived_identity,
        leaves,
        adopt_identity: args.adopt_identity,
        shared_with: Vec::new(),
        manifest,
    }
}

/// Refuse an archive that does not hold data its manifest lists and this run
/// would restore: the restore would leave that data out without a word.
///
/// The deployment files are not looked for here. `tar -t` prints a name that
/// is not ASCII in a form of its own, so those are checked once they are
/// unpacked: see [`super::files::unpack_files`].
pub(super) fn check_members(plan: &RestorePlan, members: &BTreeSet<String>) -> Result<()> {
    let manifest = &plan.manifest;
    let database = manifest.database.iter().filter(|_| plan.database);
    let models = manifest
        .models
        .iter()
        .filter(|m| plan.models.iter().any(|p| p.service_id == m.service_id));
    let components = manifest
        .components
        .iter()
        .filter(|c| plan.components.iter().any(|p| p.volume == c.volume));
    let wanted = database
        .map(|db| (db.path.as_str(), "--files-only"))
        .chain(models.filter_map(|m| Some((m.path.as_deref()?, "--no-models"))))
        .chain(components.filter_map(|c| Some((c.path.as_deref()?, "--no-components"))));
    let datasets = manifest
        .database
        .iter()
        .filter(|_| plan.datasets)
        .filter_map(|db| Some((db.datasets.as_ref()?.path.as_str(), "--files-only")));
    let missing: Vec<(&str, &str)> = wanted
        .chain(datasets)
        .filter(|(member, _)| !members.contains(*member))
        .collect();
    let Some((_, flag)) = missing.first() else {
        return Ok(());
    };
    let names: Vec<&str> = missing.iter().map(|(member, _)| *member).collect();
    Err(anyhow::anyhow!(
        "{} does not hold {}, which its manifest lists, so the archive is not complete and \
         nothing was changed; restore from another one, or leave that data out with `{flag}`",
        plan.archive.display(),
        names.join(", ")
    ))
}
