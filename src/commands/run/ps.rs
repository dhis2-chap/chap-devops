//! `chap-devops ps`, and the scope `stop` and `top` share with it.

use super::message::group_flag;
use super::{group_dir, groups, groups_dir, target};
use crate::cli::ModelPsArgs;
use crate::commands::Ctx;
use crate::commands::enable::ModelRef;
use crate::docker;
use crate::error::Result;
use crate::output::{Out, Report};
use crate::project::Project;
use crate::status::ModelState;
use serde::Serialize;
use std::path::PathBuf;
use std::time::Duration;

/// One model as `chap-devops ps` lists it.
#[derive(Debug, Serialize)]
pub struct PsRow {
    /// The group it runs in; `null` inside a deployment of the caller's own.
    pub group: Option<String>,
    #[serde(flatten)]
    pub model: ModelRef,
    /// The `chap-devops status` STATE word.
    pub state: &'static str,
    pub project_dir: PathBuf,
}

/// What `chap-devops ps` found, for `--json`.
#[derive(Debug, Serialize)]
pub(super) struct PsReport {
    pub(super) models: Vec<PsRow>,
    /// What could not be asked, which is in `messages` under `--json`.
    #[serde(skip)]
    pub(super) warnings: Vec<String>,
}

/// The deployments `ps`, `stop` and `top` look at: the one the caller is
/// inside, else every group (or the one `group` names).
pub(crate) fn scope(ctx: &Ctx, group: Option<&str>) -> Result<Vec<(Option<String>, PathBuf)>> {
    if let Some(dir) = Project::find_root(&ctx.project_dir) {
        target(ctx, group)?;
        return Ok(vec![(None, dir)]);
    }
    super::refuse_named_dir(ctx)?;
    Ok(match group {
        Some(name) => {
            let dir = group_dir(name)?;
            match Project::exists(&dir) {
                true => vec![(Some(name.to_string()), dir)],
                false => Vec::new(),
            }
        }
        None => groups()
            .into_iter()
            .map(|(name, dir)| (Some(name), dir))
            .collect(),
    })
}

/// Every model in `scope`, with its state as `chap-devops status` would say it,
/// and a warning for what could not be asked.
///
/// A group that cannot be read does not hide the others. When docker does not
/// answer at all, it is asked once: each group would wait as long for nothing.
fn find(scope: &[(Option<String>, PathBuf)]) -> Result<PsReport> {
    let mut report = PsReport {
        models: Vec::new(),
        warnings: Vec::new(),
    };
    let mut no_docker = false;
    for (group, dir) in scope {
        let named = |what: &str| match group {
            Some(group) => format!("{what} of group {group}"),
            None => what.to_string(),
        };
        let project = match Project::load(dir) {
            Ok(project) => project,
            Err(err) if scope.len() > 1 => {
                report
                    .warnings
                    .push(format!("could not read {}: {err:#}", named("the models")));
                continue;
            }
            Err(err) => return Err(err),
        };
        let asked = match no_docker {
            true => None,
            false => Some(docker::all_containers_or_why(&project)),
        };
        let containers = match asked {
            Some(Ok(containers)) => Some(containers),
            Some(Err(why)) => {
                no_docker = why.code.is_none();
                let which = match no_docker {
                    true => "the models".to_string(),
                    false => named("the models"),
                };
                report
                    .warnings
                    .push(format!("could not ask docker about {which}: {why}"));
                None
            }
            None => None,
        };
        let unasked = containers.is_none();
        let containers = containers.unwrap_or_default();
        let running = docker::running_of(&containers);
        let token = crate::api::token_for(Some(&project.dir));
        let mut status = crate::status::status(
            &project,
            &project.api_url(),
            Duration::from_secs(3),
            &running,
            token.as_deref(),
            !unasked,
        );
        // What only the container says, as `chap-devops status` shows it.
        crate::status::mark_broken(&mut status, &containers);
        crate::status::mark_paused(&mut status, &docker::paused_of(&containers));
        if unasked {
            crate::status::mark_unasked(&mut status);
        }
        report
            .models
            .extend(project.state.models.iter().map(|(id, model)| {
                PsRow {
                    group: group.clone(),
                    model: ModelRef::of(id, model, &project),
                    state: status
                        .models
                        .iter()
                        .find(|row| row.id == model.service_id)
                        .map_or(ModelState::Unknown, |row| row.state)
                        .label(),
                    project_dir: dir.clone(),
                }
            }));
    }
    Ok(report)
}

/// List the models with their state and URL.
pub fn ps(ctx: &Ctx, args: &ModelPsArgs) -> Result<()> {
    let scope = scope(ctx, args.group.as_deref())?;
    let report = find(&scope)?;
    if !ctx.out.json {
        crate::output::print_text(&ps_table(&report, &ctx.out))?;
    }
    ctx.out.report(&report, |lines| {
        say(&report, &scope, args.group.as_deref(), lines)
    })
}

/// The table of `chap-devops ps`; empty when there is no model to list.
pub(super) fn ps_table(report: &PsReport, out: &Out) -> String {
    if report.models.is_empty() {
        return String::new();
    }
    let grouped = report.models.iter().any(|row| row.group.is_some());
    let mut headers = vec!["ID", "SERVICE", "STATE", "URL"];
    if grouped {
        headers.insert(0, "GROUP");
    }
    let rows: Vec<Vec<String>> = report
        .models
        .iter()
        .map(|row| {
            let mut cells = vec![
                row.model.id.clone(),
                row.model.service_id.clone(),
                row.state.to_string(),
                row.model
                    .url
                    .clone()
                    .unwrap_or_else(|| "internal".to_string()),
            ];
            if grouped {
                cells.insert(0, row.group.clone().unwrap_or_default());
            }
            cells
        })
        .collect();
    out.table(&headers, &rows)
}

/// The lines after the table of `chap-devops ps`, or in place of it. `group` is
/// the `--group` the command was given.
pub(super) fn say(
    report: &PsReport,
    scope: &[(Option<String>, PathBuf)],
    group: Option<&str>,
    lines: &mut Report,
) {
    for warning in &report.warnings {
        lines.warning(warning.as_str());
    }
    // With nothing read, a warning is all there is to say.
    if report.models.is_empty() && !report.warnings.is_empty() {
        return;
    }
    if report.models.is_empty() {
        match (scope, group) {
            ([(None, _)], _) => lines.info("no models are enabled here"),
            ([], Some(name)) => lines.info(format!(
                "there is no `chap-devops run` group {name}; `chap-devops ps` lists every group"
            )),
            ([], None) => lines.info("nothing has been started with `chap-devops run` yet"),
            (_, Some(name)) => lines.info(format!("no model runs in group {name}")),
            (_, None) => lines.info("no model runs in a `chap-devops run` group"),
        };
        lines.hint(format!(
            "`chap-devops run <model>{}` starts one",
            group_flag(group)
        ));
        return;
    }
    if report.models.iter().any(|row| row.group.is_some()) {
        lines.hint(format!("groups live in {}", groups_dir().display()));
    }
}
