//! The first `up` of a deployment on a moving tag pulls that image first.
//!
//! Compose uses the image of a tag that is already on the machine, and that
//! image can be months old. Two components break on an old one:
//!
//! - chap-core on `master` or `dev`: the API and the worker can come from
//!   different days. The API then sends the worker arguments it does not know
//!   (`unexpected keyword argument 'queue_baselines'`), and every job fails.
//! - DHIS2 on `2.42`: the demo database that seeds it can have migrations the
//!   old image does not know, and DHIS2 then refuses to start.
//!
//! Later `up`s keep what runs; `chap-devops update` or `up --pull` move them.

use crate::commands::Ctx;
use crate::components::Component;
use crate::docker::Container;
use crate::project::{ComposeSource, Project};

/// The compose services that run the chap-core images.
pub(super) const CHAP_CORE_SERVICES: [&str; 2] = ["chap", "worker"];

/// The services of one image tag to pull before this `up`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Pull {
    pub services: Vec<String>,
    pub tag: String,
}

/// What to pull before this `up`; nothing under `--offline`.
///
/// `new_dhis2_db` is whether the DHIS2 database does not exist yet.
pub(super) fn pulls(
    project: &Project,
    before: &[Container],
    new_dhis2_db: bool,
    offline: bool,
) -> Vec<Pull> {
    if offline {
        return Vec::new();
    }
    let mut out = Vec::new();
    if chap_core_is_new(project, before) {
        out.push(Pull {
            services: CHAP_CORE_SERVICES.iter().map(|s| s.to_string()).collect(),
            tag: project.state.chap_image_tag.clone(),
        });
    }
    // Only before the database exists. A newer image migrates a database
    // forward for good, so an `up` after a `down` must not bring one.
    let tag = crate::dhis2::image::tag(project);
    if project.state.components.is_enabled(Component::Dhis2)
        && new_dhis2_db
        && crate::dhis2::image::is_moving_tag(&tag)
    {
        out.push(Pull {
            services: vec![crate::compose::DHIS2_SERVICE.to_string()],
            tag,
        });
    }
    out
}

/// Whether this deployment runs its own chap-core from published images, on a
/// moving tag, with no container of it yet.
fn chap_core_is_new(project: &Project, before: &[Container]) -> bool {
    project.state.components.is_enabled(Component::ChapCore)
        && !matches!(
            project.state.chap_compose_source,
            ComposeSource::Checkout { .. }
        )
        && !before
            .iter()
            .any(|c| CHAP_CORE_SERVICES.contains(&c.service.as_str()))
        && crate::chapcore::is_moving_tag(&project.state.chap_image_tag)
}

/// The compose arguments that pull `services`. Not `--quiet`: a first pull is
/// more than 1 GB, and the progress is what shows that it works.
pub(super) fn pull_args(services: &[String]) -> Vec<String> {
    let mut args = vec!["pull".to_string()];
    args.extend(services.iter().cloned());
    args
}

/// Pull the images of the first start on a moving tag; see the module docs. A
/// failed pull is a warning: the images on this machine still run.
pub(super) fn pull_first(ctx: &Ctx, project: &Project, before: &[Container]) {
    let new_dhis2_db = project.state.components.is_enabled(Component::Dhis2)
        && project
            .prefixed_volume(crate::compose::render::DHIS2_DB_VOLUME)
            .is_some_and(|volume| !crate::docker::volume_exists(&volume));
    for Pull { services, tag } in pulls(project, before, new_dhis2_db, ctx.registry.offline) {
        let names = services.join(", ");
        match crate::docker::run_compose(project, &pull_args(&services)) {
            Ok(0) => super::note(
                ctx,
                &ctx.out.backticks(&format!(
                    "pulled {names} first: `{tag}` is a moving tag, and this is the first start"
                )),
            ),
            _ => crate::output::warn(&format!(
                "could not pull {names} at `{tag}`, so the images on this machine start, which \
                 can be older; run `chap-devops up --pull` when the registry answers"
            )),
        }
    }
}
