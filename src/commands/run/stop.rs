//! `chap-devops stop`, and the stop key of `chap-devops top`.

use super::group::remove_if_empty;
use super::message::group_flag;
use super::ps::scope;
use super::{DEFAULT_GROUP, with_dir};
use crate::cli::ModelStopArgs;
use crate::commands::Ctx;
use crate::commands::enable::{DisableReport, enabled_id};
use crate::error::{ChapError, Result};
use crate::output::{Level, Message, Report};
use crate::project::Project;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// What `chap-devops stop` did, for `--json`.
#[derive(Debug, Serialize)]
struct StopReport {
    stopped: Vec<StoppedModel>,
    /// The groups `--purge` emptied and took away.
    removed: Vec<String>,
    /// The volumes of those groups that went with them.
    removed_volumes: Vec<String>,
}

#[derive(Debug, Serialize)]
struct StoppedModel {
    group: Option<String>,
    id: String,
    #[serde(flatten)]
    report: DisableReport,
    notes: Vec<String>,
}

/// Stop a model, or every model in scope: its container goes and its overlay
/// with it; the data volume stays unless `--purge` says otherwise, and the
/// definition of a model that was added stays too, so `chap-devops run` starts it
/// again without asking GitHub.
pub fn stop(ctx: &Ctx, args: &ModelStopArgs) -> Result<()> {
    let scope = scope(ctx, args.group.as_deref())?;
    // Which deployment holds which model, settled before anything is locked.
    let mut wanted: Vec<(Option<String>, PathBuf, String)> = Vec::new();
    // A group that cannot be read does not keep the others from a stop.
    let mut unread: Vec<String> = Vec::new();
    for (group, dir) in &scope {
        let project = match Project::load(dir) {
            Ok(project) => project,
            Err(err) if scope.len() > 1 => {
                let name = group.as_deref().unwrap_or(DEFAULT_GROUP);
                unread.push(format!("could not read group {name}: {err:#}"));
                continue;
            }
            Err(err) => return Err(err),
        };
        match &args.id {
            Some(id) => {
                if let Some(id) = enabled_id(&project, id) {
                    wanted.push((group.clone(), dir.clone(), id));
                }
            }
            None => wanted.extend(
                project
                    .state
                    .models
                    .keys()
                    .map(|id| (group.clone(), dir.clone(), id.clone())),
            ),
        }
    }
    if let Some(id) = &args.id {
        if wanted.is_empty() {
            for line in &unread {
                crate::output::warn(line);
            }
            return Err(anyhow::anyhow!(
                "{id} is not running {}; `chap-devops ps` lists what is",
                match scope.as_slice() {
                    [(None, dir)] => format!("in {}", dir.display()),
                    _ => "in any `chap-devops run` group".to_string(),
                }
            ));
        }
        if wanted.len() > 1 {
            let names: Vec<String> = wanted
                .iter()
                .filter_map(|(group, _, _)| group.clone())
                .collect();
            return Err(ChapError::Usage(format!(
                "{id} runs in the groups {}; name one with `--group {}`",
                names.join(", "),
                names[0]
            ))
            .into());
        }
    }

    let mut stopped = Vec::new();
    let stopped_dirs: Vec<PathBuf> = wanted.iter().map(|(_, dir, _)| dir.clone()).collect();
    for (group, dir, id) in wanted {
        let (report, notes) = stop_in(ctx, &dir, &id, args.purge)?;
        // The notes name commands for the deployment, which a group is
        // reached with `-C`.
        let notes = match group {
            Some(_) => notes.iter().map(|n| with_dir(n, &dir)).collect(),
            None => notes,
        };
        stopped.push(StoppedModel {
            group,
            id,
            report,
            notes,
        });
    }
    let mut removed = Vec::new();
    let mut removed_volumes = Vec::new();
    if args.purge {
        // `stop ID --purge` takes away only the group it emptied: another
        // group with no model left may be keeping data a plain `stop` kept on
        // purpose. `--group` and `--all` name the groups to empty outright.
        let emptied: Vec<&PathBuf> = stopped_dirs.iter().collect();
        for (group, dir) in &scope {
            if args.id.is_some() && !emptied.contains(&dir) {
                continue;
            }
            if let Some(group) = group
                && let Some(volumes) = remove_if_empty(group, dir)?
            {
                removed.push(group.clone());
                removed_volumes.extend(volumes);
            }
        }
    }
    let report = StopReport {
        stopped,
        removed,
        removed_volumes,
    };
    let lines = |lines: &mut Report| {
        for line in &unread {
            lines.warning(line);
        }
        if !report.stopped.is_empty() || unread.is_empty() {
            say(&report, lines);
        }
    };
    // Every model was to stop, and the ones of an unread group can still run.
    if args.id.is_none() && !unread.is_empty() {
        let mut value = serde_json::to_value(&report)?;
        value["ok"] = false.into();
        ctx.out.report(&value, lines)?;
        std::process::exit(1);
    }
    ctx.out.report_ok(&report, lines)
}

/// The closing lines of `chap-devops stop`.
fn say(report: &StopReport, lines: &mut Report) {
    if report.stopped.is_empty() {
        lines.info("nothing was running to stop");
    }
    for model in &report.stopped {
        let place = match model.group.as_deref() {
            Some(group) if group != DEFAULT_GROUP => format!(" (group {group})"),
            _ => String::new(),
        };
        lines.info(format!("stopped {}{place}", model.id));
        for note in &model.notes {
            say_note(&model.report, note, lines);
        }
    }
    for group in &report.removed {
        lines.info(format!("removed group {group}"));
    }
    for volume in &report.removed_volumes {
        lines.hint(format!("removed volume {volume}"));
    }
    match report.stopped.as_slice() {
        [] => lines.hint("`chap-devops ps` lists what runs"),
        [one] => lines.hint(format!(
            "`chap-devops run {}{}` starts it again",
            one.id,
            group_flag(one.group.as_deref())
        )),
        _ => lines.hint("`chap-devops run <model>` starts one again"),
    };
}

/// One note of a stopped model, at its level.
fn say_note(report: &DisableReport, note: &str, lines: &mut Report) {
    match note_level(report, note) {
        Level::Info => lines.info(note),
        Level::Hint => lines.hint(note),
        Level::Warning => lines.warning(note),
    };
}

/// How much a note of [`stop_in`] matters: a volume that went is info, what
/// was kept is background, and what did not work needs attention.
fn note_level(report: &DisableReport, note: &str) -> Level {
    let removed = report
        .purged
        .iter()
        .any(|volume| note == format!("removed volume {volume}"));
    match (removed, crate::commands::docker::did_not_go(note)) {
        (true, _) => Level::Info,
        (false, false) => Level::Hint,
        (false, true) => Level::Warning,
    }
}

/// What the stop key of `chap-devops top` says about a [`stop_in`] of `id` in
/// `dir`: that it stopped, or what did not work.
pub(crate) fn stop_line(
    id: &str,
    dir: &Path,
    outcome: &Result<(DisableReport, Vec<String>)>,
) -> Message {
    let (report, notes) = match outcome {
        Ok(done) => done,
        Err(err) => {
            return Message::warning(format!(
                "could not stop {id}: {}",
                with_dir(&err.to_string(), dir)
            ));
        }
    };
    let problem = notes
        .iter()
        .find(|note| note_level(report, note) == Level::Warning);
    match (problem, &report.stopped) {
        (Some(note), _) => Message::warning(format!(
            "{id} is out of the deployment, but {}",
            with_dir(note, dir)
        )),
        (None, Some(_)) => Message::info(format!("stopped {id}")),
        // No container was found, so nothing stopped.
        (None, None) => Message::info(format!("took {id} out of the deployment")),
    }
}

/// Stop one enabled model of the deployment in `dir`, printing nothing: what
/// `chap-devops stop` and the stop key of `chap-devops top` share.
pub(crate) fn stop_in(
    ctx: &Ctx,
    dir: &Path,
    id: &str,
    purge: bool,
) -> Result<(DisableReport, Vec<String>)> {
    let ctx = &Ctx {
        project_dir: dir.to_path_buf(),
        ..ctx.clone()
    };
    let (mut project, _lock) = ctx.project_mut()?;
    let id = enabled_id(&project, id).ok_or_else(|| ChapError::UnknownModel(id.to_string()))?;
    let registry = crate::commands::registry_for(ctx, Some(&project))?;
    crate::commands::enable::disable_enabled(&mut project, &registry, &id, purge, false)
}

#[cfg(test)]
mod tests;
