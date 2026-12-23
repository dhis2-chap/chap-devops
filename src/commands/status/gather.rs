//! What a deployment is doing now: the answers of its services, corrected with
//! what docker says about their containers.
//!
//! `chap-devops status` prints it and the `health` line of `chap-devops doctor`
//! adds it up, so the two cannot disagree.

use super::stale;
use crate::compose::{API_SERVICE, DHIS2_SERVICE};
use crate::docker::{self, Container};
use crate::project::Project;
use crate::status::{ApiHealth, ModelState, StatusReport, status};
use std::time::Duration;

/// The report, and the warnings that say what broke a row of it.
pub(crate) struct Gathered {
    pub report: StatusReport,
    pub warnings: Vec<String>,
}

/// Ask the services of `project`, then settle each state with its container.
///
/// `url` is another API to ask in place of this deployment's own. `containers`
/// is `None` when docker could not be asked: the states are then what the
/// services answered.
pub(crate) fn gather(
    project: &Project,
    url: Option<&str>,
    timeout: Duration,
    containers: Option<&[Container]>,
) -> Gathered {
    let own_api = url.is_none();
    let url = url.map_or_else(|| project.api_url(), str::to_string);
    let running = containers.map(docker::running_of).unwrap_or_default();
    crate::output::verbose(&format!("asking chap-core at {url}"));
    // A `--url` that is another server does not get this deployment's token.
    let token = crate::api::token_for_url(&url, Some(project));
    let mut report = status(
        project,
        &url,
        timeout,
        &running,
        token.as_deref(),
        own_api && containers.is_some(),
    );
    let mut warnings = Vec::new();
    let Some(containers) = containers else {
        return Gathered { report, warnings };
    };

    crate::status::mark_broken(&mut report, containers);
    // The two causes of a broken DHIS2 that only its whole log shows.
    let dhis2: Vec<String> = [
        stale::dhis2_image(project, &mut report, &running),
        crate::commands::docker::half_built::status_warning(project, &mut report, &running),
    ]
    .into_iter()
    .flatten()
    .collect();
    let paused = docker::paused_of(containers);
    crate::status::mark_paused(&mut report, &paused);

    if report.api_elsewhere.is_some() {
        let port = report.api_port;
        let holder = crate::ports::other_deployments(&project.dir, &docker::compose_ls_json)
            .into_iter()
            .find(|other| other.holds(port));
        crate::status::name_elsewhere(&mut report, holder.as_ref());
    }
    link_models(project, &mut report, containers);
    settle_api(&mut report, containers, own_api);
    report.unhealthy = failures(project, &report, containers);
    // The warning is the cause and the way out; the general hint for a failed
    // migration names another one.
    if !dhis2.is_empty() {
        for entry in &mut report.unhealthy {
            if entry.service == DHIS2_SERVICE {
                entry.hint = None;
            }
        }
    }
    warnings.extend(dhis2);
    warnings.extend(crate::status::paused_line(&paused));
    Gathered { report, warnings }
}

/// Which unmanaged row is one of our own models under another name, where each
/// model was added from, and which ones started moments ago.
fn link_models(project: &Project, report: &mut StatusReport, containers: &[Container]) {
    let ids: Vec<(String, String)> = containers
        .iter()
        .map(|c| (c.service.clone(), c.id.clone()))
        .collect();
    crate::status::link_strays(&mut report.models, &ids);
    for row in &mut report.models {
        row.added_from = project
            .state
            .manual
            .iter()
            .find(|(_, model)| model.service_id == row.id)
            .map(|(id, model)| (id.clone(), model.source()));
        row.young = containers
            .iter()
            .any(|c| c.service == row.id && c.is_running() && c.is_young());
    }
}

/// Whether a chap-core that does not answer is starting, down or not running.
fn settle_api(report: &mut StatusReport, containers: &[Container], own_api: bool) {
    let chap = || containers.iter().filter(|c| c.service == API_SERVICE);
    // A chap-core that started moments ago is not down, it is starting: with no
    // model depending on its healthcheck, `chap-devops up` returns before it answers.
    report.api_starting = chap()
        .any(|c| c.is_running() && (c.is_young() || c.health.eq_ignore_ascii_case("starting")));
    if !own_api || report.chap_core_elsewhere {
        return;
    }
    // A chap-core of this deployment that has no container at all has no
    // log to read either, so the error names `chap-devops up` instead.
    report.api_absent = chap().next().is_none();
    // A chap-core container that is stopped or not there is `not running`, the
    // word a component in the same state gets; `down` is a container that does
    // not answer because it is broken, one that restarts again and again too.
    let stopped = !chap().any(|c| c.is_running() || c.is_paused() || c.has_failed());
    if stopped && let ApiHealth::Down { error } = &report.api {
        report.api = ApiHealth::NotRunning {
            error: error.clone(),
        };
    }
}

/// What the logs say about the containers that fail and the services that do
/// not answer.
fn failures(
    project: &Project,
    report: &StatusReport,
    containers: &[Container],
) -> Vec<crate::diagnose::Unhealthy> {
    let api_down = matches!(
        report.api,
        ApiHealth::Down { .. } | ApiHealth::NotRunning { .. }
    );
    let also: Vec<&str> = api_down
        .then_some(API_SERVICE)
        .into_iter()
        .chain(report.components.iter().filter_map(|c| c.broken.as_deref()))
        .chain(
            report
                .models
                .iter()
                .filter(|m| m.state == ModelState::Unhealthy)
                .map(|m| m.id.as_str()),
        )
        .collect();
    crate::diagnose::failing_containers(project, containers, &also)
}
