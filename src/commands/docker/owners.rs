//! chap-core's volumes before a start: they belong to the user that its worker
//! runs as now.
//!
//! chap-core v2.10.0 changed that user from 1002 to 1000. Without this, every
//! job fails after the update with `Permission denied: '/data/logs/...'`, and
//! again after a restore of the version before.

use super::fresh::pull_args;
use crate::commands::Ctx;
use crate::components::Component;
use crate::docker::{self, owners};
use crate::project::Project;

/// The service whose user owns the volumes. The API mounts the same ones.
const WORKER: &str = "worker";

/// Give the worker's volumes to its user, when it cannot write to them.
/// `pull` is whether the start that follows brings a newer image.
///
/// Before the start and not after it: a job that waits in the queue runs as
/// soon as the worker is up. Never stops the start.
pub(crate) fn repair(ctx: &Ctx, project: &Project, pull: bool) {
    if !project.state.components.is_enabled(Component::ChapCore) {
        return;
    }
    let Some(mounts) = owners::service_mounts(project, WORKER) else {
        return;
    };
    // A volume that does not exist yet gets its owner from the image.
    let dirs: Vec<String> = mounts
        .volumes
        .iter()
        .filter(|(key, _)| {
            project
                .prefixed_volume(key)
                .is_some_and(|name| docker::volume_exists(&name))
        })
        .map(|(_, dir)| dir.clone())
        .collect();
    let Some(image) = mounts.image.filter(|_| !dirs.is_empty()) else {
        return;
    };
    let here = !docker::image_ids(std::slice::from_ref(&image)).is_empty();
    if !here && mounts.built {
        return;
    }
    // The user is the one of the image that starts, so that image comes first.
    if (pull || !here)
        && !mounts.built
        && !matches!(
            docker::run_compose(project, &pull_args(&[WORKER.to_string()])),
            Ok(0)
        )
    {
        return;
    }
    let Some(found) = owners::unwritable(project, WORKER, &dirs) else {
        return;
    };
    if found.dirs.is_empty() {
        return;
    }
    let names = found.dirs.join(", ");
    super::note(
        ctx,
        &format!(
            "giving {names} to the user of chap-core's worker, {}",
            found.user
        ),
    );
    if let Err(why) = owners::give(project, WORKER, &found) {
        crate::output::warn(&format!(
            "could not give {names} to the user of chap-core's worker ({why:#}), so its jobs can \
             fail with `Permission denied`; see `docs/troubleshooting.md`"
        ));
    }
}

/// Whether an `up` with these extra arguments starts the worker: it names no
/// service, or it names the worker.
pub(super) fn starts_worker(extra: &[String]) -> bool {
    let mut named = extra.iter().filter(|arg| !arg.starts_with('-')).peekable();
    named.peek().is_none() || named.any(|name| name == WORKER)
}
