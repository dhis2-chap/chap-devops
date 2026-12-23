//! The backtests of `chap-devops bench --write`, as the Modeling App's
//! evaluation and benchmark pages start them: one `create-backtests`
//! request for each run, with every model under one specification. Each
//! backtest job queues the baselines its specification does not have yet
//! (`run_baseline` jobs); the run waits for those too, because the benchmark
//! page is only complete when they end.
//!
//! The times are the jobs' own, from `start_time` and `end_time` in
//! `/v1/jobs`, not the polls: a poll every 3 s cannot time a job of 2 s.
//! chap-core sets `start_time` when it queues the job (`BUGS.md`), so the
//! time of a job is its wait for a worker and its run together.

use super::write::{Backtest, POLL};
use crate::api::Api;
use crate::commands::Ctx;
use crate::commands::chap_jobs::{job_list, job_status, jobs_of, post};
use crate::commands::modeltest::first_line;
use crate::error::Result;
use crate::jobs::Outcome;
use serde_json::Value;
use std::collections::BTreeSet;
use std::time::Instant;

/// The job type of a baseline run.
pub const BASELINE_JOB: &str = "run_baseline";

/// The ids of the baseline jobs chap-core lists now, so that the run can
/// tell its own from the ones before it. An error when chap-core does not
/// give the list: without it, every old baseline would look like a new one.
pub fn baseline_jobs(api: &Api) -> Result<BTreeSet<String>> {
    let jobs = job_list(api, &format!("/v1/jobs?type={BASELINE_JOB}"))?;
    Ok(jobs.into_iter().map(|j| j.id).collect())
}

/// The dataset and the model in the name of a baseline job. The name is
/// `baseline/<model>`, and `<dataset>/baseline/<model>` in a chap-core newer
/// than v2.9.0.
pub fn baseline_of(name: &str) -> (Option<&str>, &str) {
    match name.rsplit_once("baseline/") {
        Some((dataset, model)) => (dataset.strip_suffix('/'), model),
        None => (None, name),
    }
}

/// Start `runs` runs of `models` (id and name) on `dataset`, one
/// `create-backtests` request each, and give a row for each job.
pub fn start(
    api: &Api,
    models: &[(i64, String)],
    dataset: i64,
    stamp: &str,
    runs: u32,
) -> Vec<Backtest> {
    let mut rows = Vec::new();
    for number in 1..=runs {
        if crate::interrupt::requested() {
            break;
        }
        let body = serde_json::json!({
            "name": format!("bench-{stamp}-{number}"),
            "modelIds": models.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>(),
            "datasetId": dataset,
        });
        let sent = Instant::now();
        let answer = post(api, "/v1/analytics/create-backtests", &body);
        let request_seconds = sent.elapsed().as_secs_f64();
        match answer {
            Ok(answer) => {
                let specification_id = answer.get("specificationId").and_then(Value::as_i64);
                let jobs = answer
                    .get("jobs")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if jobs.is_empty() {
                    rows.push(Backtest {
                        number,
                        model: models
                            .iter()
                            .map(|(_, n)| n.as_str())
                            .collect::<Vec<_>>()
                            .join(","),
                        status: "not started".to_string(),
                        request_seconds: Some(request_seconds),
                        problem: Some("chap-core gave no job ids".to_string()),
                        ..Backtest::default()
                    });
                }
                for job in jobs {
                    let model_id = job.get("configuredModelId").and_then(Value::as_i64);
                    let model = models
                        .iter()
                        .find(|(id, _)| Some(*id) == model_id)
                        .map(|(_, name)| name.clone())
                        .unwrap_or_else(|| model_id.map(|id| id.to_string()).unwrap_or_default());
                    let id = job.get("jobId").and_then(Value::as_str).map(str::to_string);
                    rows.push(Backtest {
                        number,
                        model,
                        status: "PENDING".to_string(),
                        problem: id.is_none().then(|| "chap-core gave no job id".to_string()),
                        job: id,
                        specification_id,
                        request_seconds: Some(request_seconds),
                        ..Backtest::default()
                    });
                }
            }
            Err(e) => rows.push(Backtest {
                number,
                model: models
                    .iter()
                    .map(|(_, n)| n.as_str())
                    .collect::<Vec<_>>()
                    .join(","),
                status: "not started".to_string(),
                request_seconds: Some(request_seconds),
                problem: Some(first_line(&e.to_string())),
                ..Backtest::default()
            }),
        }
    }
    rows
}

/// Poll every job until it ends, adding the baseline jobs that were not in
/// `before` as they appear, except the ones whose name says that they are for
/// another dataset than `dataset`. Another person's baseline can still be
/// among them: only its backtest shows whose it is. Returns whether Ctrl-C
/// stopped the wait.
pub fn wait(
    ctx: &Ctx,
    api: &Api,
    rows: &mut Vec<Backtest>,
    before: &BTreeSet<String>,
    dataset: Option<&str>,
    until: Instant,
) -> bool {
    if rows.iter().all(|r| r.job.is_none()) {
        return crate::interrupt::requested();
    }
    loop {
        let mut running = 0;
        for row in rows.iter_mut().filter(|r| r.job.is_some() && !r.ended) {
            let job = row.job.clone().unwrap_or_default();
            match job_status(api, &job) {
                Ok(status) => {
                    row.ended = !Outcome::of(&status).is_running();
                    row.status = status;
                    if !row.ended {
                        running += 1;
                    }
                }
                Err(e) => {
                    ctx.out
                        .verbose(&format!("job {job}: {}", first_line(&e.to_string())));
                    running += 1;
                }
            }
        }
        // After the statuses: a backtest job queues its baselines before it
        // ends, so once all have ended, this list has every baseline.
        match job_list(api, &format!("/v1/jobs?type={BASELINE_JOB}")) {
            Ok(jobs) => {
                for job in jobs {
                    let (on, model) = baseline_of(&job.name);
                    let elsewhere = on.is_some() && dataset.is_some() && on != dataset;
                    let known = rows.iter().any(|r| r.job.as_ref() == Some(&job.id));
                    if elsewhere || known || before.contains(&job.id) {
                        continue;
                    }
                    let ended = !job.outcome().is_running();
                    running += usize::from(!ended);
                    rows.push(Backtest {
                        number: 0,
                        model: model.to_string(),
                        baseline: true,
                        ended,
                        status: job.status,
                        job: Some(job.id),
                        ..Backtest::default()
                    });
                }
            }
            Err(e) => {
                ctx.out.verbose(&first_line(&e.to_string()));
                running += 1;
            }
        }
        if running == 0 {
            return false;
        }
        if crate::interrupt::requested() {
            return true;
        }
        if Instant::now() + POLL >= until {
            return false;
        }
        ctx.out.verbose(&format!("{running} jobs still running"));
        std::thread::sleep(POLL);
    }
}

/// Fill in what the job list says about each job: its time, from the queue
/// to its end, and whether a baseline did not apply to the data. chap-core
/// ends such a baseline with `SUCCESS` and the result `null`.
pub fn settle(api: &Api, rows: &mut [Backtest]) {
    let ids: Vec<&str> = rows.iter().filter_map(|r| r.job.as_deref()).collect();
    let jobs = jobs_of(api, &ids);
    for row in rows.iter_mut() {
        let Some(job) = jobs
            .iter()
            .find(|j| Some(j.id.as_str()) == row.job.as_deref())
        else {
            continue;
        };
        row.seconds = job.seconds().filter(|_| row.ended);
        row.not_applicable = row.baseline
            && job.outcome() == Outcome::Done
            && job.result.as_deref().map(str::trim) == Some("null");
    }
}
