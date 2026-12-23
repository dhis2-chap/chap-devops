//! `chap-devops status` — chap-core health and registered services.

use crate::cli::StatusArgs;
use crate::commands::Ctx;
use crate::docker;
use crate::error::Result;
use crate::output::{Out, Report};
use crate::status::{ApiHealth, ModelState, ModelStatus, StatusReport, exit_failure};
use std::collections::BTreeSet;
use std::time::Duration;

/// What a project with no containers at all is told, instead of a table of
/// rows that all say the same thing.
const NOT_RUNNING: &str = "Chap is not running; start it with `chap-devops up`";

/// The name the chap-core line opens with, and the one the component lines are
/// padded to line up with.
const CHAP_CORE_LABEL: &str = "chap-core";

/// Probe the API and print a [`StatusReport`].
///
/// Exits non-zero when anything this deployment declares is not where it should
/// be - the API down, a model not registered, a component not up - so
/// `chap-devops status` can gate a script or a CI step. [`exit_failure`] is that one
/// rule for every deployment shape. The rows have already named what is wrong,
/// so the exit is silent; an API that is not answering gets the one error line
/// it needs, because nothing else on the screen says why.
///
/// A deployment that has never been started is reported as exactly that -
/// unless `--url` names an API explicitly, which means the caller is asking
/// about that API and not about the containers on this machine.
pub fn run(ctx: &Ctx, args: &StatusArgs) -> Result<()> {
    let project = ctx.project()?;

    // Docker is asked first: the containers decide both what the STATE column
    // says and whether there is a deployment here to report on at all. It is
    // best-effort, as everywhere - `None` means docker could not be asked,
    // which is not the same as a project with no containers.
    let mut warnings = Vec::new();
    let (containers, unasked) = match docker::all_containers_or_why(&project) {
        Ok(containers) => (Some(containers), None),
        Err(why) => (None, Some(why)),
    };
    let running: BTreeSet<String> = containers
        .as_deref()
        .map(docker::running_of)
        .unwrap_or_default();
    // The read-only mark and the rest of an instance config are read from the
    // file, which a running container read only when it started.
    if let Some(containers) = containers.as_deref() {
        let up: Vec<docker::Container> = containers
            .iter()
            .filter(|c| c.is_running())
            .cloned()
            .collect();
        warnings.extend(crate::commands::docker::edited_config_warnings(
            &project, &up,
        ));
    }
    let found = gather(
        &project,
        args.url.as_deref(),
        Duration::from_secs(args.timeout),
        containers.as_deref(),
    );
    let mut report = found.report;
    warnings.extend(found.warnings);
    // A docker that is not installed is worth a word only when the report has
    // a row that needs it: `status --url` is a question about an API. A docker
    // that did not answer always is.
    if let Some(why) = unasked
        && (crate::status::mark_unasked(&mut report) || why.ran())
    {
        warnings.push(format!("could not ask docker about this deployment: {why}"));
    }
    // Which build a moving tag is on is the caller's to fill in too: `master`
    // is the same name whatever it points at today, and the digest the image was
    // pulled at is the only thing on the line that says which one that is.
    if report.chap_tag_moving
        && let Some(containers) = containers.as_deref()
    {
        report.chap_build = docker::running_build(containers, crate::compose::API_SERVICE);
    }
    // How much data OGS holds is the caller's to fill in, as the unhealthy
    // containers are: it is read from inside the running container, and this
    // is the half that has docker. An instance that is not running is not
    // measured here at all - `chap-devops doctor` reads its volume instead, where
    // the question is what a `down --volumes` would destroy.
    if running.contains(crate::compose::OGS_SERVICE)
        && let Some(row) = report
            .components
            .iter_mut()
            .find(|c| c.name == crate::compose::OGS_SERVICE)
    {
        row.data_bytes = docker::ogs_data_bytes(&project);
    }
    let up = matches!(report.api, ApiHealth::Up { .. });
    // A chap-core elsewhere is not this deployment's to start, so its error
    // line is the answer, not `chap-devops up`.
    let never_started = args.url.is_none()
        && !up
        && !report.chap_core_elsewhere
        && matches!(containers.as_deref(), Some(containers) if containers.is_empty());
    let warn = |lines: &mut Report| {
        for warning in &warnings {
            lines.warning(warning.as_str());
        }
    };
    if never_started {
        // The JSON report is the same document either way; only the human
        // rendering collapses to what matters when nothing has run.
        if !ctx.out.json {
            crate::output::print_text(&not_running_rows(&report, &ctx.out))?;
        }
        ctx.out.report(&report, |lines| {
            warn(lines);
            not_running_lines(&report, lines);
        })?;
        std::process::exit(1);
    }

    if !ctx.out.json {
        crate::output::print_text(&rows(&report, &ctx.out))?;
    }
    let external = project.state.components.chap_core_external.is_some();
    let error = api_error(&report);
    ctx.out.report(&report, |lines| {
        warn(lines);
        closing(&report, external, lines);
        // Under --json a second document on stdout would break a parser of
        // one, so the error line is one of the messages.
        if let Some(error) = error.as_deref().filter(|_| ctx.out.json) {
            lines.warning(error);
        }
    })?;

    match error {
        Some(error) if !ctx.out.json => Err(anyhow::anyhow!(error)),
        // Everything else is the one rule, and it is silent: the model table
        // said which models are missing and the component lines said which
        // component is not up, so an error line would be the third telling.
        _ if exit_failure(&report) => std::process::exit(1),
        _ => Ok(()),
    }
}

/// The warning for a running service whose instance config changed after its
/// container started. The service may still run on the old settings.
pub(crate) fn edited_config_line(service: &str) -> String {
    let file = crate::commands::docker::MOUNTED_CONFIGS
        .iter()
        .find(|(name, ..)| *name == service)
        .map(|(_, dir, file)| format!("{dir}/{file}"))
        .unwrap_or_else(|| "its config".to_string());
    format!(
        "`{file}` changed after the {service} container started, so {service} may still use \
         the old settings; run `chap-devops restart {service}` to apply it"
    )
}

/// The rows a deployment with no containers at all still prints, above the
/// lines from [`not_running_lines`].
///
/// A deployment that is chap-core and nothing else prints no rows: a table
/// whose every row says "not running" says nothing the one line does not, and
/// a pipe still gets the one line it has always parsed.
///
/// A deployment with components has more than that to show - which components
/// it is made of, and where each of them will answer - and those rows are
/// recorded state rather than an answer docker had to give, so they are known
/// whether anything is up or not. The model table stays out: nothing can have
/// registered with a chap-core that has never started.
fn not_running_rows(report: &StatusReport, out: &Out) -> String {
    if report.components.is_empty() {
        return String::new();
    }
    let mut text = service_lines(report, out);
    text.push('\n');
    text
}

/// The chap-core line and one line per component: the part of the report that
/// says what this deployment is made of and where each piece answers.
///
/// Shared with [`not_running`], where these lines are the whole of what there
/// is to say. The component set is recorded in `.chap-devops/components.yaml`, so
/// these rows exist whether anything is running or not.
fn service_lines(report: &StatusReport, out: &Out) -> String {
    let chap_core = !matches!(report.api, ApiHealth::Off);
    let mut text = String::new();
    // The name column is padded to the widest of the lines that are actually
    // printed, and the padding sits outside the styled span so a coloured name
    // is the same width as a plain one.
    let width = report
        .components
        .iter()
        .map(|c| c.name.chars().count())
        .chain(chap_core.then_some(CHAP_CORE_LABEL.chars().count()))
        .max()
        .unwrap_or(0);
    let pad = |name: &str| " ".repeat(width.saturating_sub(name.chars().count()));
    // The STATE column the same way: measured on what is printed, so `up`
    // under `starting` leaves the addresses in one column.
    let api_state = api_cell(out, report);
    let states: Vec<String> = report
        .components
        .iter()
        .map(|component| component_cell(out, component.state))
        .collect();
    let elsewhere = out.dim("elsewhere");
    let state_width = states
        .iter()
        .chain(chap_core.then_some(&api_state))
        .chain(report.dhis2_external.is_some().then_some(&elsewhere))
        .map(|cell| console::measure_text_width(cell))
        .max()
        .unwrap_or(0);
    let state_pad =
        |cell: &str| " ".repeat(state_width.saturating_sub(console::measure_text_width(cell)));

    // A deployment without chap-core has no line for it: there is no API on
    // that port, and "down" would read as a fault rather than as a choice.
    if chap_core {
        text.push_str(&format!(
            "{}{}   {}{}   {}",
            out.heading(CHAP_CORE_LABEL),
            pad(CHAP_CORE_LABEL),
            api_state,
            state_pad(&api_state),
            out.value(&report.api_url)
        ));
        let version = report.version.label();
        if !version.is_empty() {
            text.push_str(&format!("   {}", out.dim(&version)));
        }
        // A moving tag names no image, so the line says which one it is on.
        if report.chap_tag_moving {
            let build = crate::status::moving_build_cell(
                &report.chap_tag,
                report.chap_build.as_deref(),
                report.version.revision.as_deref(),
            );
            if !build.is_empty() {
                text.push_str(&format!("   {}", out.dim(&build)));
            }
        }
        // Last on the line, always present: "off" is the answer an operator
        // has to be able to see, and a blank space would not say it.
        text.push_str(&format!(
            "   {} {}",
            out.dim("auth:"),
            if report.auth {
                out.ok("on")
            } else {
                out.warn("off")
            }
        ));
        text.push('\n');
    }
    // The components sit directly under chap-core, in the order they are
    // rendered into the compose files.
    for (component, state) in report.components.iter().zip(&states) {
        text.push_str(&format!(
            "{}{}   {state}{}   {}",
            out.heading(&component.name),
            pad(&component.name),
            state_pad(state),
            match component.state {
                crate::status::ComponentState::NotRunning
                | crate::status::ComponentState::Unknown => out.dim(&component.reach),
                _ => out.value(&component.reach),
            }
        ));
        // What the instance holds, when it could be had: a count and a size
        // are the two questions an operator opens the OGS landing page for.
        for fact in component_facts(component) {
            text.push_str(&format!("   {}", out.dim(&fact)));
        }
        // Last on the line, like chap-core's `auth:`: an instance that refuses
        // every write over HTTP is something an operator has to be able to see
        // without opening a file.
        if component.read_only {
            text.push_str(&format!("   {}", out.dim("read-only")));
        }
        text.push('\n');
    }
    // A DHIS2 recorded with `chap-devops dhis2 use` is part of the picture without
    // being this deployment's to run or to ask: it is named, and the command
    // that asks it is named with it.
    if let Some(url) = &report.dhis2_external {
        let name = crate::compose::DHIS2_SERVICE;
        text.push_str(&format!(
            "{}{}   {elsewhere}{}   {}   {}\n",
            out.heading(name),
            pad(name),
            state_pad(&elsewhere),
            out.value(url),
            out.dim(&out.backticks("`chap-devops dhis2 show` asks it"))
        ));
    }
    text
}

/// The human rendering of the rows: what the deployment is made of and the
/// model table. The lines under them come from [`closing`].
fn rows(report: &StatusReport, out: &Out) -> String {
    let mut text = service_lines(report, out);

    let has_api = !matches!(report.api, ApiHealth::Off);
    // A refused token hides the registry, so every row would be a guess.
    let registry_unread = matches!(report.api, ApiHealth::Rejected { .. });
    if !report.models.is_empty() && !registry_unread {
        let rows: Vec<Vec<String>> = report
            .models
            .iter()
            .map(|m| {
                vec![
                    m.id.clone(),
                    state_cell(out, m.state),
                    reach_cell(out, m, has_api),
                    out.dim(&m.last_ping.clone().unwrap_or_else(|| "-".to_string())),
                ]
            })
            .collect();
        // A blank line between the service lines and the table; with no
        // service lines, the table is the first line.
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&out.table(&["MODEL", "STATE", "REACH", "LAST PING"], &rows));
    }
    // The blank line above the closing lines. An API that is down or refused
    // the token has none: the error line says why.
    if matches!(report.api, ApiHealth::Off | ApiHealth::Up { .. }) {
        text.push('\n');
    }
    text
}

/// The STATE cell of the chap-core line.
///
/// A container that is up and failing its healthcheck is a different answer
/// from a port nobody is listening on, and it is the one that says where to
/// look: the container is there, and it is the container that is wrong.
///
/// A container that is stopped or not there is `not running`, as for a
/// component; `down` is a container that runs and does not answer.
fn api_cell(out: &Out, report: &StatusReport) -> String {
    match (&report.api, report.api_container_unhealthy()) {
        (ApiHealth::Up { .. }, _) => out.ok("up"),
        (ApiHealth::Rejected { .. }, _) => out.bad("up, token rejected"),
        (ApiHealth::Down { .. }, false) if report.api_starting => out.warn("starting"),
        (ApiHealth::NotRunning { .. }, _) => out.bad("not running"),
        (_, true) => out.bad("down (container unhealthy)"),
        (_, false) => out.bad("down"),
    }
}

/// The facts one component line carries beyond its address: how many datasets
/// OGS holds and how much disk its data takes.
///
/// Both are silent when they could not be had - an instance that is down, a
/// docker that could not be asked, an older OGS without the JSON list - so
/// the line is the one it has always been rather than one with holes in it.
pub fn component_facts(component: &crate::status::ComponentStatus) -> Vec<String> {
    let mut facts = Vec::new();
    if let Some(count) = component.datasets {
        facts.push(format!(
            "{count} dataset{}",
            if count == 1 { "" } else { "s" }
        ));
    }
    if let Some(bytes) = component.data_bytes {
        facts.push(format!("{} data", crate::backup::human_size(bytes)));
    }
    facts
}

/// The state cell of one component line, coloured the way the model rows are.
fn component_cell(out: &Out, state: crate::status::ComponentState) -> String {
    use crate::status::ComponentState;
    let label = state.label();
    match state {
        ComponentState::Up => out.ok(label),
        ComponentState::Starting | ComponentState::Paused | ComponentState::Unknown => {
            out.warn(label)
        }
        ComponentState::Unhealthy | ComponentState::NotRunning => out.bad(label),
    }
}

/// The STATE cell, coloured by what the state means for the operator.
fn state_cell(out: &Out, state: ModelState) -> String {
    let label = state.label();
    match state {
        ModelState::Registered | ModelState::Up => out.ok(label),
        ModelState::RunningNotRegistered
        | ModelState::RunningNotAnswering
        | ModelState::NotConfigured
        | ModelState::Paused
        | ModelState::Unknown => out.warn(label),
        ModelState::NotRunning | ModelState::Unreachable | ModelState::Unhealthy => out.bad(label),
        ModelState::Unmanaged => out.dim(label),
    }
}

/// The REACH cell: the host port this deployment published, or the fact that
/// there is none and chap-core's proxy is the way in, when there is a
/// chap-core.
///
/// `--json` keeps saying `internal` and `http://localhost:5001`, which is
/// what a script already matches on; this is the column a human reads, and it
/// says the same thing as `chap-devops models list` and the browser.
fn reach_cell(out: &Out, model: &ModelStatus, has_api: bool) -> String {
    if let Some(port) = model.host_port {
        return out.key(&format!("port {port}"));
    }
    if model.reach == INTERNAL {
        return out.dim(crate::status::no_port_label(has_api));
    }
    // An unmanaged service: whatever URL chap-core has for it.
    dash(&model.reach)
}

/// What [`crate::status::ModelStatus::reach`] says for a model that publishes
/// no host port.
const INTERNAL: &str = "internal";

/// Empty cells read badly in a table; a dash says "the API did not tell us".
fn dash(value: &str) -> String {
    if value.is_empty() {
        "-".to_string()
    } else {
        value.to_string()
    }
}

mod closing;
mod down;
mod gather;
mod stale;
#[cfg(test)]
mod tests;

#[cfg(test)]
use closing::nothing_running_line;
use closing::{closing, not_running_lines};
use down::api_error;
pub(crate) use down::way_out;
pub(crate) use gather::gather;
