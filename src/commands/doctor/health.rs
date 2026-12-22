//! The `health` line: whether the deployment is up, from the same step that
//! `chap-devops status` prints.

use super::*;
use crate::diagnose::headline;
use crate::status::EMPTY;

/// The fix for a row that `chap-devops status` says more about.
const ASK_STATUS: &str = "run `chap-devops status` for what to do about each one";

/// The models and the components that are not up, as `NAME (STATE)`. The
/// models that did not register are on the line already.
fn not_up(report: &StatusReport) -> Vec<String> {
    let models = report
        .models
        .iter()
        .filter(|m| m.state.is_problem() && !report.missing.contains(&m.id))
        .map(|m| format!("{} ({})", m.id, m.state.label()));
    let components = report
        .components
        .iter()
        .filter(|c| c.state.is_problem())
        .map(|c| format!("{} ({})", c.name, c.state.label()));
    components.chain(models).collect()
}

/// What a deployment without chap-core adds up to: its components, and its
/// models by their own `/health`.
fn components_only_verdict(report: &StatusReport) -> (Status, String, Option<String>) {
    let down = not_up(report);
    if down.is_empty() {
        let up: Vec<&str> = report
            .components
            .iter()
            .map(|c| c.name.as_str())
            .chain(report.models.iter().map(|m| m.id.as_str()))
            .collect();
        return (
            Status::Ok,
            format!("no chap-core here; up: {}", up.join(", ")),
            None,
        );
    }
    (
        Status::Warn,
        format!("no chap-core here; not up: {}", down.join(", ")),
        Some(ASK_STATUS.to_string()),
    )
}

/// What a chap-core that does not answer adds up to: the line of its log that
/// names the cause, and the way out that `chap-devops status` gives.
fn api_down_verdict(report: &StatusReport, error: &str) -> (Status, String, Option<String>) {
    if let Some(elsewhere) = &report.api_elsewhere {
        return (Status::Fail, elsewhere.clone(), None);
    }
    let way_out = crate::commands::status::way_out(report);
    if report.api_starting {
        return (
            Status::Warn,
            format!("chap-core at {} is starting", report.api_url),
            way_out,
        );
    }
    let failure = report.api_failure();
    // Whatever its container last said about itself beats the connection
    // error out here, which is only the symptom.
    let cause = failure.and_then(headline).map(|line| first_line(&line));
    let detail = match report.api_container_unhealthy() {
        // A container that is up and unhealthy is a sharper answer than "the
        // port does not answer".
        true => format!(
            "the chap container is up and unhealthy{}",
            cause.map(|line| format!(": {line}")).unwrap_or_default()
        ),
        false => format!(
            "chap-core at {} is {}: {}",
            report.api_url,
            match report.api {
                ApiHealth::NotRunning { .. } => "not running",
                _ => "down",
            },
            cause.as_deref().unwrap_or(error)
        ),
    };
    let fix = failure
        .and_then(|entry| entry.hint.clone())
        .or(way_out)
        .unwrap_or_else(|| format!("run `chap-devops logs {API_SERVICE}` to see why"));
    (Status::Fail, detail, Some(fix))
}

/// What the running deployment adds up to.
pub fn stack_verdict(report: &StatusReport) -> (Status, String, Option<String>) {
    match &report.api {
        ApiHealth::Off => components_only_verdict(report),
        ApiHealth::Down { error } | ApiHealth::NotRunning { error } => {
            api_down_verdict(report, error)
        }
        ApiHealth::Rejected { .. } => (
            Status::Fail,
            format!(
                "chap-core at {} is up and did not accept the API token",
                report.api_url
            ),
            Some(
                "`chap-devops auth show --reveal` prints the token in .env; after `chap-devops auth \
                 rotate` or `enable`, `chap-devops up` hands it to chap-core"
                    .to_string(),
            ),
        ),
        ApiHealth::Up { .. } => {
            let mut problems = Vec::new();
            if !report.missing.is_empty() {
                problems.push(format!("not registered: {}", report.missing.join(", ")));
            }
            let down = not_up(report);
            if !down.is_empty() {
                problems.push(format!("not up: {}", down.join(", ")));
            }
            if !problems.is_empty() {
                return (
                    Status::Warn,
                    format!(
                        "chap-core up at {}, {}",
                        report.api_url,
                        problems.join("; ")
                    ),
                    Some(ASK_STATUS.to_string()),
                );
            }
            (
                Status::Ok,
                format!(
                    "chap-core up at {}, {} of {} models registered",
                    report.api_url,
                    report.expected.len(),
                    report.expected.len()
                ),
                // Registration is a heartbeat, so a green line here is not proof
                // that any of these models can produce a prediction. There is a
                // check that settles it, and `doctor` cannot make it: it runs the
                // models, which takes minutes.
                (!report.expected.is_empty()).then(|| crate::status::TEST_HINT.to_string()),
            )
        }
    }
}

/// The way out when nothing runs: "Chap" only where this deployment has a
/// chap-core of its own to start.
fn start_fix(own_chap_core: bool) -> &'static str {
    match own_chap_core {
        true => "run `chap-devops up` to start Chap",
        false => "run `chap-devops up` to start the deployment",
    }
}

/// The `health` line, which has nothing to check when nothing was started.
pub(super) fn stack_check(project: &Project, containers: Option<&[docker::Container]>) -> Check {
    const ID: &str = "health";
    const NAME: &str = "health";
    let components = &project.state.components;
    if !components.has_chap_core_api()
        && project.state.models.is_empty()
        && components.enabled().is_empty()
    {
        return Check::skip(ID, NAME, EMPTY);
    }
    if containers.is_none() && components.chap_core_external.is_none() {
        return Check::skip_with(
            ID,
            NAME,
            "docker did not say which containers of this deployment run",
            "run `chap-devops ps -v` to see what docker answers",
        );
    }
    // A container that does not stay up is not a deployment that nobody
    // started, and a chap-core elsewhere answers whatever runs here.
    let started = containers
        .unwrap_or_default()
        .iter()
        .any(|c| c.is_running() || c.has_failed());
    if !started && components.chap_core_external.is_none() {
        return Check::skip_with(
            ID,
            NAME,
            "no container of this deployment is running",
            start_fix(components.chap_core.enabled),
        );
    }
    let found = crate::commands::status::gather(project, None, STACK_TIMEOUT, containers);
    Check::from_verdict(ID, NAME, stack_verdict(&found.report))
}

#[cfg(test)]
mod tests;
