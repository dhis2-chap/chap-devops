//! `chap-devops bench --write --sizes 500x520w,3000x120m`: the same run once
//! for each dataset size, side by side.
//!
//! Each size runs as a child `bench` with `--json`, with the locations,
//! periods and period type of that size. With `--fresh-database`, chap-core's
//! database is emptied before each size: `chap` and `worker` stop, the
//! database is dropped and made again, and chap-core makes its tables and
//! configured models again when it starts.

use super::compare::{Child, child, exit, table, warnings};
use crate::api::Api;
use crate::cli::{BenchArgs, Size};
use crate::commands::Ctx;
use crate::error::{ChapError, Result};
use crate::project::Project;
use serde_json::Value;
use std::time::{Duration, Instant};

/// How long chap-core may take to answer after the database was emptied.
const READY_TIMEOUT: Duration = Duration::from_secs(180);

/// The options of a child run for `size`.
pub fn size_args(size: &Size) -> Vec<String> {
    let kind = match size.period_type {
        crate::synthetic::PeriodType::Week => "week",
        crate::synthetic::PeriodType::Month => "month",
    };
    [
        "--locations".to_string(),
        size.locations.to_string(),
        "--periods".to_string(),
        size.periods.to_string(),
        "--period-type".to_string(),
        kind.to_string(),
    ]
    .to_vec()
}

/// The deployment whose database `--fresh-database` empties, or `None`
/// without `--fresh-database`. A chap-core at `--url` is refused.
pub fn fresh_project(ctx: &Ctx, args: &BenchArgs, local: bool) -> Result<Option<Project>> {
    match (args.fresh_database, local) {
        (false, _) => Ok(None),
        (true, true) => Ok(Some(ctx.project()?)),
        (true, false) => Err(ChapError::Usage(
            "--fresh-database empties the database of this deployment's chap-core, so it \
             cannot be used with --url; leave out --url, or --fresh-database"
                .into(),
        )
        .into()),
    }
}

pub fn run(ctx: &Ctx, args: &BenchArgs, local: bool) -> Result<()> {
    let project = fresh_project(ctx, args, local)?;
    crate::interrupt::install();
    let mut runs: Vec<(Size, Child)> = Vec::new();
    let mut failed = None;
    for size in &args.sizes {
        if crate::interrupt::requested() {
            break;
        }
        if let Some(project) = &project
            && let Err(e) = fresh_database(ctx, project)
        {
            failed = Some(format!("could not empty the database before {size}: {e}"));
            break;
        }
        if crate::interrupt::requested() {
            break;
        }
        crate::output::notice(&format!("running size {size}"));
        match child(&size_args(size)) {
            Ok(run) => runs.push((*size, run)),
            Err(_) if crate::interrupt::requested() => break,
            Err(why) => {
                failed = Some(format!(
                    "the run of size {size} failed: {why}; run it alone with `chap-devops bench --write` \
                     and the same options"
                ));
                break;
            }
        }
    }
    let stopped = crate::interrupt::requested();

    if !ctx.out.json && !runs.is_empty() {
        let headers: Vec<String> = runs.iter().map(|(s, _)| s.to_string()).collect();
        let values: Vec<Value> = runs.iter().map(|(_, r)| r.value.clone()).collect();
        crate::output::print_text(&table(ctx, &headers, &values))?;
    }
    let value = serde_json::json!({
        "fresh_database": args.fresh_database,
        "runs": runs.iter().map(|(size, run)| serde_json::json!({
            "size": size.to_string(),
            "locations": size.locations,
            "periods": size.periods,
            "result": run.value,
        })).collect::<Vec<_>>(),
    });
    ctx.out.report(&value, |lines| {
        let done: Vec<String> = runs.iter().map(|(s, _)| s.to_string()).collect();
        lines.info(format!(
            "ran {} of {} sizes ({}){}",
            runs.len(),
            args.sizes.len(),
            done.join(", "),
            if args.fresh_database {
                ", each on an empty database"
            } else {
                ""
            }
        ));
        for warning in warnings(runs.iter().map(|(s, r)| (format!("size {s}"), r))) {
            lines.warning(warning);
        }
        if stopped {
            lines.warning("stopped by Ctrl-C");
        }
        if let Some(why) = &failed {
            lines.warning(why.as_str());
        }
    })?;
    exit(
        stopped,
        failed.is_some() || !runs.iter().all(|(_, r)| r.passed),
    )
}

/// Empty chap-core's database: stop `chap` and `worker`, drop the database
/// and make it again, remove the files of its datasets, start them, and wait until chap-core answers. They
/// start again after a step that failed too. Ctrl-C ends the wait.
pub fn fresh_database(ctx: &Ctx, project: &Project) -> Result<()> {
    crate::output::notice("emptying chap-core's database");
    let compose = |args: &[&str]| -> Result<()> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        match crate::docker::compose_output(project, &args)? {
            (0, _, _) => Ok(()),
            (_, _, err) => Err(anyhow::anyhow!(
                "`docker compose {}` failed: {}",
                args.join(" "),
                err.lines().last().unwrap_or("no reason given")
            )),
        }
    };
    // `IF EXISTS`: after a run that failed between the two statements, the
    // next run makes the database again.
    let emptied = compose(&["stop", "chap", "worker"]).and_then(|()| {
        compose(&[
            "exec",
            "-T",
            "postgres",
            "sh",
            "-c",
            "psql -U \"$POSTGRES_USER\" -d postgres -v ON_ERROR_STOP=1 \
             -c \"DROP DATABASE IF EXISTS \\\"$POSTGRES_DB\\\" WITH (FORCE)\" \
             -c \"CREATE DATABASE \\\"$POSTGRES_DB\\\"\"",
        ])
    });
    // After the database: files that no dataset names are only disk space, and
    // a dataset without its files cannot be read.
    if emptied.is_ok()
        && let Some(volume) = project.prefixed_volume(crate::compose::DATASETS_VOLUME)
        && crate::docker::volume_found(&volume) == Some(true)
        && let Err(e) = crate::backup::empty_volume(&volume)
    {
        crate::output::warn(&format!(
            "{e:#}; the files of the old datasets stay on the disk, and nothing reads them"
        ));
    }
    let started = compose(&["start", "chap", "worker"]);
    match (emptied, started) {
        (Ok(()), Ok(())) => {}
        (Err(e), Ok(())) => {
            return Err(anyhow::anyhow!(
                "{e}; `chap` and `worker` were started again, but chap-core's database can be \
                 missing; run the same command again to make it"
            ));
        }
        (Ok(()), Err(e)) => return Err(anyhow::anyhow!("{e}; run `chap-devops up`")),
        (Err(e), Err(_)) => {
            return Err(anyhow::anyhow!(
                "{e}; `chap` and `worker` did not start again, and chap-core's database can be \
                 missing; run `chap-devops up`, then run the same command again to make it"
            ));
        }
    }
    let api = Api::new(
        &project.api_url(),
        crate::api::token_for(Some(&project.dir)),
        Duration::from_secs(5),
    );
    let started = Instant::now();
    ctx.out.verbose("waiting for chap-core to answer");
    loop {
        if matches!(api.send("GET", "/health", None), Ok(a) if a.is_success()) {
            return Ok(());
        }
        if crate::interrupt::requested() {
            return Ok(());
        }
        if started.elapsed() >= READY_TIMEOUT {
            return Err(anyhow::anyhow!(
                "chap-core did not answer {} s after its database was emptied; \
                 `chap-devops logs chap` shows why",
                READY_TIMEOUT.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
