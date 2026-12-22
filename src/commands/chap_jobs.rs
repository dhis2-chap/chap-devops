//! The chap-core jobs a command starts and waits for: post the request,
//! poll the job, read what it wrote or why it failed, and delete the rows
//! it made. `models test --backtest` and `bench --write` use them.

use crate::api::Api;
use crate::commands::Ctx;
use crate::commands::modeltest::first_line;
use crate::error::Result;
use crate::jobs::{self, Job};
use crate::modeltest;
use crate::output::Message;
use std::time::{Duration, Instant};

mod baselines;

/// The chap-core a command talks to: `--url`, else this deployment's.
pub(crate) struct Target {
    pub base: String,
    pub token: Option<String>,
    /// Whether it is this deployment's own chap-core, so its logs are here.
    pub local: bool,
}

/// [`Target`] for `command`, which names the command in the error a
/// deployment without chap-core gets.
pub(crate) fn chap_core(ctx: &Ctx, url: Option<&str>, command: &str) -> Result<Target> {
    let (base, project, local) = match url {
        Some(url) => (
            url.trim().to_string(),
            crate::project::Project::find(&ctx.project_dir).ok(),
            false,
        ),
        None => {
            let project =
                ctx.project()
                    .map_err(|e| match e.downcast_ref::<crate::error::ChapError>() {
                        Some(crate::error::ChapError::NotAProject(dir)) => anyhow::anyhow!(
                            "{} is not a chap-devops deployment; run {command} in one, or give \
                         the chap-core API with `--url URL`",
                            dir.display()
                        ),
                        _ => e,
                    })?;
            crate::components::require_chap_core(&project.state.components, command)?;
            (project.api_url(), Some(project), true)
        }
    };
    let token = crate::api::token_for_url(&base, project.as_ref());
    Ok(Target { base, token, local })
}

impl Target {
    /// A client for it, whose messages give commands that reach it.
    pub fn api(&self, timeout: Duration) -> Api {
        Api::new(&self.base, self.token.clone(), timeout).by_url(!self.local)
    }
}

/// `POST path` with a JSON body, where a non-2xx is an error.
pub(crate) fn post(api: &Api, path: &str, body: &serde_json::Value) -> Result<serde_json::Value> {
    post_text(api, path, &serde_json::to_string(body)?)
}

/// [`post`] with a body that is already JSON text, for a body too large to
/// build as a [`serde_json::Value`].
pub(crate) fn post_text(api: &Api, path: &str, text: &str) -> Result<serde_json::Value> {
    let answer = api.send_json("POST", path, Some(text))?;
    if !answer.is_success() {
        return Err(api.status_error(path, &answer));
    }
    answer
        .json()
        .ok_or_else(|| anyhow::anyhow!("{} did not answer with JSON", api.url(path)))
}

/// Poll one job until it is no longer running.
///
/// `Ok(None)` when the deadline passed or Ctrl-C was pressed first, which
/// leaves the job running: chap-core is doing the work and stopping it is the
/// operator's call, so the caller names the job rather than cancelling it.
pub(crate) fn wait(
    ctx: &Ctx,
    api: &Api,
    job: &str,
    every: Duration,
    until: Instant,
) -> Result<Option<String>> {
    loop {
        let status = job_status(api, job)?;
        if !jobs::Outcome::of(&status).is_running() {
            return Ok(Some(status));
        }
        if crate::interrupt::requested() || Instant::now() + every >= until {
            return Ok(None);
        }
        ctx.out.verbose(&format!("job {job} {status}"));
        std::thread::sleep(every);
    }
}

/// The jobs that `path` lists.
pub(crate) fn job_list(api: &Api, path: &str) -> Result<Vec<Job>> {
    serde_json::from_value(api.get_json(path)?)
        .map_err(|e| anyhow::anyhow!("could not read the job list from {}: {e}", api.url(path)))
}

/// The list entries of the jobs with these ids, or none when chap-core does
/// not give them.
pub(crate) fn jobs_of(api: &Api, ids: &[&str]) -> Vec<Job> {
    if ids.is_empty() {
        return Vec::new();
    }
    let query: Vec<String> = ids
        .iter()
        .map(|id| crate::api::query_pair("ids", id))
        .collect();
    job_list(api, &crate::api::with_query(jobs::JOBS_PATH, &query)).unwrap_or_default()
}

/// The status from `GET /v1/jobs/{id}`.
pub(crate) fn job_status(api: &Api, job: &str) -> Result<String> {
    let path = format!("{}/{}", jobs::JOBS_PATH, crate::api::encode(job));
    let answer = api.send("GET", &path, None)?;
    if !answer.is_success() {
        return Err(api.status_error(&path, &answer));
    }
    Ok(jobs::status_in(&answer.text()))
}

/// The row a finished job wrote, from `GET /v1/jobs/{id}/database_result`.
pub(crate) fn database_result(api: &Api, job: &str) -> Option<i64> {
    let path = format!(
        "{}/{}/database_result",
        jobs::JOBS_PATH,
        crate::api::encode(job)
    );
    let answer = api.send("GET", &path, None).ok()?;
    if !answer.is_success() {
        return None;
    }
    answer.json()?.get("id")?.as_i64()
}

/// Why a failed job failed, and what to run about it.
///
/// The reason comes from the log, which has the model's own error; the `error`
/// of the job is only chap-core's exception. The rule for picking the line out
/// of it is the one `chap-devops jobs logs` already uses.
pub(crate) fn job_failure(api: &Api, job: &str) -> (String, String) {
    let next = format!("run {}", api.job_command("logs", job));
    let path = format!("{}/{}/logs", jobs::JOBS_PATH, crate::api::encode(job));
    let text = match api.send("GET", &path, None) {
        Ok(answer) if answer.is_success() => match answer.json() {
            Some(serde_json::Value::String(text)) => text,
            _ => answer.text().into_owned(),
        },
        _ => String::new(),
    };
    // The model's own error stream first, then chap-core's record of it: a
    // job that failed before the model was reached has no stderr section at
    // all, and the traceback is then the whole of the answer.
    match jobs::stderr_hint(&text).or_else(|| modeltest::log_hint(&text)) {
        Some(hint) => (hint, next),
        None => (
            "the job failed and its log says nothing more".to_string(),
            next,
        ),
    }
}

/// Delete the rows this run created, and nothing else: [`delete_rows`] with
/// the backtests that chap-core's baselines wrote on `dataset`, which the job
/// `dataset_job` of the run made.
pub(crate) fn drop_rows(
    ctx: &Ctx,
    api: &Api,
    made: &[i64],
    dataset: Option<i64>,
    dataset_job: &str,
    keep: bool,
) -> Vec<Message> {
    let mut backtests = dataset
        .map(|dataset| baselines::rows(ctx, api, dataset, dataset_job))
        .unwrap_or_default();
    backtests.extend_from_slice(made);
    delete_rows(ctx, api, backtests, dataset, keep)
}

/// Delete `backtests` and then `dataset`, or keep them with `keep`. Returns
/// what was kept or left behind, for the closing lines.
///
/// The rows go in the order chap-core accepts: the backtests first, then the
/// dataset they point at. Each backtest is one request: chap-core deletes the
/// forecasts of a backtest one row at a time, and a batch of large backtests
/// runs past the API worker's timeout (`BUGS.md`).
pub(crate) fn delete_rows(
    ctx: &Ctx,
    api: &Api,
    mut backtests: Vec<i64>,
    dataset: Option<i64>,
    keep: bool,
) -> Vec<Message> {
    backtests.sort_unstable();
    backtests.dedup();
    if keep {
        return kept_line(api, &backtests, dataset)
            .map(Message::info)
            .into_iter()
            .collect();
    }
    delete_paths(ctx, api, &row_paths(&backtests, dataset))
}

/// `DELETE` each of `paths` in turn, with a warning for each one that stays.
pub(crate) fn delete_paths(ctx: &Ctx, api: &Api, paths: &[String]) -> Vec<Message> {
    let mut lines = Vec::new();
    for path in paths {
        let why = match api.send("DELETE", path, None) {
            Ok(answer) if answer.is_success() => {
                ctx.out.verbose(&format!("deleted {path}"));
                continue;
            }
            Ok(answer) => answer.status_line(),
            Err(err) => first_line(&err.to_string()),
        };
        lines.push(Message::warning(format!(
            "could not delete {path} ({why}); remove it with {}",
            api.command("DELETE", path)
        )));
    }
    lines
}

/// What to delete, in order: each backtest, then the dataset.
pub(crate) fn row_paths(backtests: &[i64], dataset: Option<i64>) -> Vec<String> {
    backtests
        .iter()
        .map(|id| format!("/v1/crud/backtests/{id}"))
        .chain(dataset.map(|id| format!("/v1/crud/datasets/{id}")))
        .collect()
}

/// The line for `--keep`: what was kept, and the commands that remove it.
fn kept_line(api: &Api, backtests: &[i64], dataset: Option<i64>) -> Option<String> {
    let ids: Vec<String> = backtests.iter().map(i64::to_string).collect();
    let delete = |what: &str, id: &str| api.command("DELETE", &format!("/v1/crud/{what}/{id}"));
    let dataset_command = |d: i64| delete("datasets", &d.to_string());
    Some(match (ids.as_slice(), dataset) {
        ([], None) => return None,
        ([], Some(d)) => format!("kept dataset {d}; remove it with {}", dataset_command(d)),
        ([one], None) => format!(
            "kept backtest {one}; remove it with {}",
            delete("backtests", one)
        ),
        ([one], Some(d)) => format!(
            "kept backtest {one} and dataset {d}; remove them with {} then {}",
            delete("backtests", one),
            dataset_command(d)
        ),
        (several, None) => format!(
            "kept backtests {}; remove each with {}",
            and_list(several),
            delete("backtests", "ID")
        ),
        (several, Some(d)) => format!(
            "kept backtests {} and dataset {d}; remove each backtest with {}, then the dataset with {}",
            and_list(several),
            delete("backtests", "ID"),
            dataset_command(d)
        ),
    })
}

/// `a`, `a and b`, `a, b and c`.
pub(crate) fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests;
