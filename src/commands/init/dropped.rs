//! What a re-init takes away from the deployment it writes over: components,
//! their compose files, model overlays and the containers behind them.

use super::components::parse_component_list;
use crate::cli::InitArgs;
use crate::components::{COMPONENTS_FILE, Component, Components};
use crate::compose::Selection;
use crate::project::{BASE_COMPOSE, CHAP_DEVOPS_COMPOSE, EnabledModel, Project, compose_files_for};
use std::path::{Path, PathBuf};

/// The components the previous deployment had that this run does not ask for.
///
/// `init` starts the component set over from the flags, exactly as it starts the
/// model set over from `--models`. That is worth saying out loud, because the
/// default for everything but chap-core is *off*: a directory that had `ogs` and
/// is re-initialised without `--with ogs` loses it without the run mentioning
/// the component at all. The same goes for one that `--only` does not name,
/// chap-core included. One in `asked_off` was asked for, so it gets no warning.
pub(super) fn dropped_components(
    previous: &Components,
    now: &Components,
    asked_off: &[Component],
) -> Vec<Component> {
    crate::commands::components::disabled_between(previous, now)
        .into_iter()
        .filter(|component| !asked_off.contains(component))
        .collect()
}

/// The components this run was told to leave out, by `--without` or by
/// `--chap-core-url`, which names a chap-core instead of this deployment's own.
pub(super) fn asked_off(args: &InitArgs) -> Vec<Component> {
    let mut off = parse_component_list(args.without.as_deref()).unwrap_or_default();
    if args.chap_core_url.is_some() {
        off.push(Component::ChapCore);
    }
    off
}

/// The warning one dropped component gets: what goes, and how to keep it.
///
/// `only` is the `--only` of this run, which `--with` cannot be added to.
pub(super) fn component_dropped(component: Component, only: Option<&str>) -> String {
    let name = component.name();
    let goes = match component {
        Component::ChapCore => format!(
            "{BASE_COMPOSE} and {CHAP_DEVOPS_COMPOSE} are removed and its data volumes are left \
             behind"
        ),
        _ => format!(
            "{} is removed and its data volume is left behind",
            component.compose_file().unwrap_or(COMPONENTS_FILE)
        ),
    };
    let keep = match only.map(str::trim) {
        None => format!("--with {name}"),
        Some("none") => format!("--only {name}"),
        Some(only) => format!("--only {only},{name}"),
    };
    format!(
        "this directory had the {name} component and this run does not ask for it, so {goes}; \
         re-run with `{keep}` to keep it"
    )
}

/// The warning for a chap-core elsewhere that the previous deployment used
/// and this run does not name, or `None` when there is none to lose.
pub(super) fn external_dropped(previous: &Components, now: &Components) -> Option<String> {
    let external = previous.chap_core_external.as_ref()?;
    if now.chap_core_external.is_some() {
        return None;
    }
    Some(format!(
        "this directory used the chap-core at {url} and this run does not ask for it; re-run \
         with `--chap-core-url {url}` to keep it",
        url = external.url
    ))
}

/// Stop and remove the containers of everything this re-init takes away: the
/// components that are going, and the model services whose overlays are about to
/// be deleted.
///
/// Best-effort about docker like every other step that needs it, and asked
/// nothing at all when there is nothing going, so the common `init` over a fresh
/// directory spawns no docker at all.
pub(super) fn stop_dropped(
    previous: &Project,
    components: &Components,
    selection: &Selection,
) -> Vec<String> {
    let mut notes = crate::commands::components::stop_disabled_components(
        previous,
        &previous.state.components,
        components,
    );
    // The overlays of models that are not coming back are removed a moment
    // later, so their containers are stopped on the same terms a component's
    // are. A model the new selection keeps is rewritten by apply() instead and
    // stays up.
    let going: Vec<String> = previous
        .state
        .models
        .iter()
        .filter(|(id, model)| !kept_by(selection, id, model))
        .map(|(_, model)| model.service_id.clone())
        .collect();
    if going.is_empty() {
        return notes;
    }
    notes.extend(crate::commands::docker::stop_and_remove(
        previous,
        &|service| {
            going
                .iter()
                .any(|id| service == id || service == format!("{id}-init"))
        },
    ));
    notes
}

/// Whether the new selection brings a model the previous project had back, by
/// either of the two names it can be asked for.
pub(super) fn kept_by(selection: &Selection, id: &str, model: &EnabledModel) -> bool {
    selection
        .enable
        .iter()
        .any(|req| req.id == id || req.id == model.service_id)
}

/// Delete the component compose files the previous deployment had and the new
/// component set does not bring back, chap-core's two included, and report them.
///
/// Nothing else would: once `.chap-devops/project.yaml` has been rewritten without
/// them they are in neither `compose_files` nor `rendered_files`, so `chap-devops
/// sync` does not see them as its own any more and would leave them in the
/// directory for good.
pub(super) fn remove_dropped_component_files(
    dir: &Path,
    previous: &Components,
    now: &Components,
) -> Vec<PathBuf> {
    let keeping = compose_files_for(now);
    let mut removed = Vec::new();
    for file in compose_files_for(previous) {
        if keeping.contains(&file) {
            continue;
        }
        let path = dir.join(&file);
        if path.is_file() && std::fs::remove_file(&path).is_ok() {
            removed.push(path);
        }
    }
    removed
}

/// Delete every overlay a previous project in `dir` owned.
///
/// All of them go: `init` starts the state over, so a model the new selection
/// keeps is rewritten by [`apply()`](crate::compose::apply()) a moment later,
/// and one it drops would otherwise linger unreferenced while still holding its
/// host port against the allocator. Only files the old `.chap-devops/models.yaml`
/// lists are touched; a hand-written overlay is none of `init`'s business, and
/// a directory without a readable state file has nothing to clean up.
///
/// Returns the ones that are not coming back, for the report.
pub(super) fn remove_stale_overlays(dir: &Path, selection: &Selection) -> Vec<PathBuf> {
    let Ok(previous) = Project::load(dir) else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    for (id, model) in &previous.state.models {
        let path = dir.join(&model.compose_file);
        if !path.is_file() || std::fs::remove_file(&path).is_err() {
            continue;
        }
        if !kept_by(selection, id, model) {
            removed.push(path);
        }
    }
    removed
}
