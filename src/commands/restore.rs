//! `chap-devops backup restore` — put a deployment back from an archive.
//!
//! The order matters and is the whole design:
//!
//! 1. unpack the files and check that the archive holds everything its
//!    manifest lists, then stop `chap`, `worker`, the model services and any
//!    component whose volume is about to be swapped, so nothing writes while
//!    their storage changes under them (skipped when nothing is running),
//! 2. write the project files back and re-render the compose files from the
//!    `.chap-devops/` that just arrived. Everything after this step works from the
//!    project as it now is - its compose file list, its components, its
//!    credentials - and not from the one this process started with,
//! 3. `pg_restore` into a new database of a postgres started just for this,
//!    after `select 1` has proved the connection works,
//! 4. empty and refill each model's data volume through its init container,
//!    then hand it back to the model's numeric uid:gid,
//! 5. the same for each component data volume, through a busybox container,
//! 6. `docker compose up -d`.
//!
//! Nothing is touched before the plan has been printed and confirmed, and the
//! one thing a restore never takes from the archive is the compose project
//! name: that is the destination's identity. See
//! [`crate::backup::restored_compose_project`].

mod database;
mod datasets;
mod dhis2;
mod files;
mod lines;
mod plan;
mod volumes;

use crate::backup::{self, RestorePlan, Stage};
use crate::cli::RestoreArgs;
use crate::commands::Ctx;
use crate::docker;
use crate::error::{ChapError, Result};
use crate::interrupt;
use crate::output;
use crate::project::Project;
use database::restore_database;
use files::{restore_files, unpack_files};
use lines::{restored_line, say, unfinished_line};
use plan::{archived_identity, check_members, plan, read_manifest};
use serde::Serialize;
use std::collections::BTreeSet;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use volumes::{restore_components, restore_models};

/// The shape of `chap-devops backup restore --json`.
#[derive(Debug, Serialize)]
pub struct RestoreReport {
    pub plan: RestorePlan,
    /// Project files written, relative to the project directory.
    pub files: Vec<String>,
    /// Optional `.chap-devops/` state files removed because the archive carries
    /// none: the deployment it came from had none, so keeping this one's
    /// would mix two deployments' state. See [`files::OPTIONAL_STATE`].
    pub removed_state: Vec<String>,
    /// The copy of the replaced `.env`, when one was kept.
    pub env_backup: Option<String>,
    /// `.env` variables left at this deployment's values rather than the
    /// archive's, because the database volume they open stayed. See
    /// [`backup::keep_credentials`].
    pub kept_credentials: Vec<String>,
    /// Whether the database was restored.
    pub database: bool,
    /// Whether chap-core's datasets volume was refilled with it.
    pub datasets: bool,
    /// What `pg_restore` complained about while succeeding.
    pub database_warnings: Vec<String>,
    /// Model service ids whose data volume was refilled.
    pub models: Vec<String>,
    /// The service of each component volume that was refilled, as the plan
    /// names it: `dhis2` and `dhis2-db` for DHIS2's two, where the component
    /// name alone would say `dhis2` twice.
    pub components: Vec<String>,
    /// Services that were stopped first.
    pub stopped: Vec<String>,
    /// Whether Chap was started again.
    pub started: bool,
    /// What needs attention, for the closing lines.
    #[serde(skip)]
    pub warnings: Vec<String>,
    /// What the step that runs now leaves half-written if it stops, for the
    /// error of a restore that does not finish.
    #[serde(skip)]
    pub half_done: Option<String>,
}

/// Read the archive, confirm, then restore.
pub fn run(ctx: &Ctx, args: &RestoreArgs) -> Result<()> {
    let (project, _lock) = ctx.project_to_restore()?;
    let archive = crate::ports::real_path(&args.archive);
    if !archive.is_file() {
        return Err(anyhow::anyhow!("{} is not a file", archive.display()));
    }

    let manifest = read_manifest(&archive)?;
    backup::check_manifest_files(&manifest, &archive)?;
    let members: BTreeSet<String> = backup::tar_list(&archive)?.into_iter().collect();
    // Files-only never looks at Docker, so it also never asks it what is up.
    let up = match args.files_only {
        true => BTreeSet::new(),
        false => services_up(&project)?,
    };
    let archived_identity = archived_identity(&archive, &manifest)?;
    let mut plan = plan(&project, &archive, manifest, &up, archived_identity, args);
    check_members(&plan, &members)?;
    // An archive with a name that this deployment does not have, taken over.
    if plan.adopt_identity
        && plan.archived_compose_project.is_some()
        && project.compose_project_name().as_deref() != Some(plan.compose_project.as_str())
    {
        if !args.files_only {
            check_not_running(&plan.compose_project)?;
        }
        // Asked before the restore writes this directory into the record,
        // which keeps one directory per name.
        let files_only = args.files_only;
        plan.shared_with =
            crate::known::claimed_elsewhere(&plan.compose_project, &project.dir, &|| {
                (!files_only).then(docker::compose_ls_json).flatten()
            });
    }

    if plan.is_empty() {
        return Err(anyhow::anyhow!(
            "{} holds nothing this run would restore",
            archive.display()
        ));
    }
    confirm(ctx, &plan, args.yes)?;

    let mut report = RestoreReport {
        files: Vec::new(),
        removed_state: Vec::new(),
        env_backup: None,
        kept_credentials: Vec::new(),
        database: false,
        datasets: false,
        database_warnings: Vec::new(),
        models: Vec::new(),
        components: Vec::new(),
        stopped: Vec::new(),
        started: false,
        warnings: Vec::new(),
        half_done: None,
        plan,
    };

    // Not before the question: a handler would keep Ctrl-C from ending it.
    interrupt::install();
    let result = restore(ctx, project, &archive, args, &mut report);
    if result.is_err() {
        // The report that would carry them is not printed.
        for warning in &report.warnings {
            output::warn(warning);
        }
    }
    result?;
    ctx.out.report(&report, |lines| say(&report, lines))
}

/// Everything after the yes: the archive is unpacked and checked, then the
/// data is replaced, then the deployment is started.
///
/// Ctrl-C stops it at the next step, with the state it leaves and the stage
/// removed. A second Ctrl-C exits at once.
fn restore(
    ctx: &Ctx,
    project: Project,
    archive: &Path,
    args: &RestoreArgs,
    report: &mut RestoreReport,
) -> Result<()> {
    let stage = Stage::new(&project.chap_devops_dir(), "restore")?;
    let unpacked = match report.plan.files.is_empty() {
        true => None,
        // Before anything is stopped or replaced, so an archive that is not
        // complete changes nothing.
        false => Some(unpack_files(archive, &stage, &report.plan)),
    };
    let unpacked = match unpacked.transpose() {
        Err(_) if interrupt::requested() => return Err(interrupted(report)),
        unpacked => unpacked?,
    };
    let project = match replace(ctx, project, archive, &stage, unpacked, args, report) {
        Ok(project) => project,
        Err(_) if interrupt::requested() => return Err(interrupted(report)),
        Err(err) => {
            return Err(err.context(format!(
                "the restore did not finish: {}; fix the cause, then run \
                 `chap-devops backup restore` again",
                unfinished_line(report)
            )));
        }
    };
    if report.plan.start {
        start(ctx, &project, report)?;
        report.started = true;
    }
    Ok(())
}

/// Stop what writes to the data, then replace the files, the database and the
/// volumes. Gives back the deployment as the restored files describe it.
fn replace(
    ctx: &Ctx,
    mut project: Project,
    archive: &Path,
    stage: &Stage,
    unpacked: Option<PathBuf>,
    args: &RestoreArgs,
    report: &mut RestoreReport,
) -> Result<Project> {
    stop_first(&project, report)?;
    if let Some(from) = unpacked {
        go_on()?;
        // Everything below works from the deployment the archive just made of
        // this directory: the `-f` list it renders may now hold
        // compose.ogs.yml, and the credentials the database is reached with
        // are the ones in the `.env` that arrived.
        project = restore_files(ctx, &project, &from, args, report)?;
    }
    if report.plan.database {
        go_on()?;
        restore_database(&project, archive, stage, report)?;
    }
    if !report.plan.models.is_empty() {
        restore_models(&project, archive, stage, report)?;
    }
    if !report.plan.components.is_empty() {
        restore_components(&project, archive, stage, report)?;
    }
    Ok(project)
}

/// Stop the services of the plan. A restore that takes over another compose
/// project name stops the whole deployment, because nothing in this directory
/// reaches its containers afterwards.
fn stop_first(project: &Project, report: &mut RestoreReport) -> Result<()> {
    let services = report.plan.stop.clone();
    if services.is_empty() {
        return Ok(());
    }
    let mut args = vec!["stop".to_string()];
    if report.plan.leaves.is_none() {
        args.extend(services.iter().cloned());
    }
    report.half_done = Some(format!(
        "some of {} may be stopped; `chap-devops up` starts them",
        services.join(", ")
    ));
    compose(project, &args)?;
    report.half_done = None;
    report.stopped = services;
    Ok(())
}

/// An error when Ctrl-C was pressed: asked before each step that changes
/// data, so that a restore stops between two of them.
pub(super) fn go_on() -> Result<()> {
    match interrupt::requested() {
        true => Err(anyhow::anyhow!("stopped by Ctrl-C")),
        false => Ok(()),
    }
}

/// The error of a restore that Ctrl-C stopped: the state it leaves.
fn interrupted(report: &RestoreReport) -> anyhow::Error {
    ChapError::Interrupted(format!(
        "{}; run `chap-devops backup restore` again",
        unfinished_line(report)
    ))
    .into()
}

/// The services of this deployment with a container that is up, paused ones
/// included: a paused container holds its volume too.
///
/// An error when docker does not say. A service that runs and is taken for a
/// stopped one would have its volume emptied under it.
fn services_up(project: &Project) -> Result<BTreeSet<String>> {
    docker::running_containers_or_why(project)
        .map(|containers| docker::service_names(&containers).into_iter().collect())
        .map_err(|why| {
            anyhow::anyhow!(
                "chap-devops cannot tell which services run, so nothing was changed: {why}; start \
                 Docker, or write a missing compose file again with `chap-devops sync`, then run \
                 the restore again"
            )
        })
}

/// Refuse to take over the compose project `name` while its containers run,
/// from another directory: this restore would refill their volumes under them.
fn check_not_running(name: &str) -> Result<()> {
    match docker::project_is_running(name) {
        Some(false) => Ok(()),
        Some(true) => Err(anyhow::anyhow!(
            "containers of {name} run, and this restore takes over that name and replaces its \
             data, so nothing was changed; run `docker compose -p {name} stop`, then run the \
             restore again"
        )),
        None => Err(anyhow::anyhow!(
            "docker is not answering, so chap-devops cannot tell whether containers of {name} \
             run, and nothing was changed; start Docker, then run the restore again"
        )),
    }
}

/// Print the plan and get a yes, or explain why there is no way to ask.
fn confirm(ctx: &Ctx, plan: &RestorePlan, yes: bool) -> Result<()> {
    let text = backup::plan_text(plan);
    // stdout under --json belongs to the report alone.
    if ctx.out.json {
        eprint!("{text}");
    } else {
        crate::output::print_text(&text)?;
        let _ = std::io::stdout().flush();
    }
    if yes {
        return Ok(());
    }
    if !std::io::stdin().is_terminal() {
        return Err(anyhow::anyhow!(
            "this overwrites the deployment and there is no terminal to confirm at; \
             pass --yes"
        ));
    }
    eprint!("\nrestore over this deployment? [y/N] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|e| anyhow::anyhow!("reading the answer: {e}"))?;
    if answer.trim().eq_ignore_ascii_case("y") || answer.trim().eq_ignore_ascii_case("yes") {
        return Ok(());
    }
    Err(anyhow::anyhow!("cancelled; nothing was changed"))
}

/// Run a compose command with inherited stdio, failing on a non-zero exit.
fn compose(project: &Project, args: &[String]) -> Result<()> {
    let code = docker::run_compose(project, args)?;
    if code != 0 {
        return Err(ChapError::DockerFailed(code).into());
    }
    Ok(())
}

/// Start the deployment the way `chap-devops up` does: the port check first, then
/// `docker compose up -d`.
///
/// The data is back whether or not the start works, so a failure says what
/// was restored before it says why the start failed.
fn start(ctx: &Ctx, project: &Project, report: &RestoreReport) -> Result<()> {
    let restored = restored_line(report);
    let stopped = || {
        ChapError::Interrupted(format!(
            "{restored}, and did not start the deployment; run `chap-devops up` to start it"
        ))
    };
    if interrupt::requested() {
        return Err(stopped().into());
    }
    if let Err(why) = crate::commands::docker::preflight(ctx, project, false) {
        // The data steps may have started postgres or dhis2-db, so "nothing
        // was started" is true of the start alone and is left out.
        let why = why.to_string().replacen("; nothing was started", "", 1);
        return Err(anyhow::anyhow!(
            "{restored}, and did not start the deployment: {why}\n  if you move the port, run `chap-devops up` to start it"
        ));
    }
    crate::commands::docker::owners::repair(ctx, project, false);
    let code = docker::run_compose(project, &["up".to_string(), "-d".to_string()])?;
    if code != 0 && interrupt::requested() {
        return Err(stopped().into());
    }
    if code != 0 {
        return Err(anyhow::anyhow!(
            "{restored}, and `docker compose up -d` exited {code}; fix what the lines above say, \
             then run `chap-devops up`"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
