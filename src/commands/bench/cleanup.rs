//! What `chap-devops bench --write` deletes at its end: the rows that this
//! run made, and no others.
//!
//! The backtest of a job that the run started is its own. No request of the
//! run names a baseline: chap-core runs each baseline once for a backtest
//! specification, and every backtest with that specification uses the
//! result. So a baseline is the run's only when it has a specification of
//! the run and the run made the dataset too. Every other baseline stays, and
//! the report names it when it can be from this run.

use super::predict::{self, Prediction};
use super::write::Backtest;
use crate::api::Api;
use crate::commands::Ctx;
use crate::commands::chap_jobs::{and_list, delete_rows, row_paths};
use crate::output::Message;
use std::collections::BTreeSet;

/// The specifications that chap-core gave the run's own backtests.
pub fn specifications(runs: &[Backtest]) -> BTreeSet<i64> {
    runs.iter()
        .filter(|r| !r.baseline)
        .filter_map(|r| r.specification_id)
        .collect()
}

/// Whether `run` is a baseline of another specification than the ones in
/// `own`. Without one in `own`, nothing shows whose it is.
pub fn is_other(run: &Backtest, own: &BTreeSet<i64>) -> bool {
    run.baseline && !own.is_empty() && run.specification_id.is_some_and(|s| !own.contains(&s))
}

/// Leave out the baselines that another person's backtest queued: their
/// backtest has a specification that no backtest of the run has.
pub fn leave_out_others(ctx: &Ctx, runs: &mut Vec<Backtest>) {
    let own = specifications(runs);
    runs.retain(|r| {
        let other = is_other(r, &own);
        if other {
            ctx.out.verbose(&format!(
                "left out baseline {} (job {}): it is not from this run",
                r.model,
                r.job.as_deref().unwrap_or_default()
            ));
        }
        !other
    });
}

/// The backtests to delete, and the baselines to keep and name. `made` is
/// whether the run made the dataset.
pub fn split(runs: &[Backtest], made: bool) -> (Vec<i64>, Vec<i64>) {
    let own = specifications(runs);
    let mut mine = BTreeSet::new();
    let mut kept = BTreeSet::new();
    for run in runs {
        let Some(id) = run.backtest_id else { continue };
        let ours =
            !run.baseline || (made && run.specification_id.is_some_and(|s| own.contains(&s)));
        match ours {
            true => mine.insert(id),
            false => kept.insert(id),
        };
    }
    kept.retain(|id| !mine.contains(id));
    (mine.into_iter().collect(), kept.into_iter().collect())
}

/// Delete what the run made, or keep it with `keep` or while a job still
/// uses it. Returns the lines that say what was deleted and what was kept.
pub fn finish(
    ctx: &Ctx,
    api: &Api,
    runs: &[Backtest],
    prediction: Option<&Prediction>,
    dataset: i64,
    made: bool,
    keep: bool,
) -> Vec<Message> {
    let (mine, kept) = split(runs, made);
    let made_dataset = made.then_some(dataset);
    let running = runs.iter().filter(|r| r.job.is_some() && !r.ended).count();
    if running > 0 || prediction.is_some_and(Prediction::is_running) {
        return still_running(api, running, &mine, prediction, made_dataset);
    }
    let mut lines = prediction
        .map(|p| predict::drop_rows(ctx, api, p, keep))
        .unwrap_or_default();
    lines.extend(delete_rows(ctx, api, mine.clone(), made_dataset, keep));
    if lines.is_empty() {
        lines.push(Message::info(deleted_line(made_dataset, &mine)));
    }
    if !kept.is_empty() {
        let ids: Vec<String> = kept.iter().map(i64::to_string).collect();
        let (noun, each, id) = match ids.as_slice() {
            [one] => ("backtest", "it", one.as_str()),
            _ => ("backtests", "each", "ID"),
        };
        let line = |why: &str| {
            format!(
                "kept the baseline {noun} {}, because {why}; remove {each} with {}",
                and_list(&ids),
                api.command("DELETE", &format!("/v1/crud/backtests/{id}"))
            )
        };
        lines.push(match made {
            false => Message::info(line(&format!(
                "other backtests on dataset {dataset} can use {}",
                if kept.len() == 1 { "it" } else { "them" }
            ))),
            true => Message::warning(line("chap-core did not show that this run made it")),
        });
    }
    lines
}

/// Why the rows stay while `running` backtest jobs or the prediction still
/// use them, and how to remove them later, in the order chap-core accepts.
fn still_running(
    api: &Api,
    running: usize,
    mine: &[i64],
    prediction: Option<&Prediction>,
    dataset: Option<i64>,
) -> Vec<Message> {
    let mut paths = Vec::new();
    if let Some(p) = prediction {
        if p.is_running() {
            paths.push("/v1/crud/predictions/ID".to_string());
            paths.push(format!("/v1/crud/datasets/ID of `{}`", p.name));
        }
        paths.extend(predict::paths(p));
    }
    paths.extend(row_paths(mine, None));
    if running > 0 {
        paths.push("/v1/crud/backtests/ID of each job".to_string());
    }
    paths.extend(row_paths(&[], dataset));
    let what = match dataset {
        Some(d) => format!("dataset {d} and the backtests"),
        None => "the backtests".to_string(),
    };
    vec![
        Message::warning(format!("kept {what}, because some jobs still run")),
        Message::info(format!(
            "when the jobs end, {} gives each ID; then remove the rows with {}, in this order: {}",
            api.job_command("show", "JOB"),
            api.command("DELETE", "PATH"),
            paths.join(", ")
        )),
    ]
}

/// What the cleanup deleted, when it deleted all of it.
pub fn deleted_line(dataset: Option<i64>, backtests: &[i64]) -> String {
    let backtests = match backtests.len() {
        0 => None,
        1 => Some("1 backtest".to_string()),
        n => Some(format!("{n} backtests")),
    };
    match (dataset, backtests) {
        (Some(d), Some(b)) => {
            format!("deleted dataset {d} and the {b} the run made; --keep keeps them")
        }
        (Some(d), None) => format!("deleted dataset {d}, which the run made; --keep keeps it"),
        (None, Some(b)) => format!("deleted the {b} the run made; --keep keeps them"),
        (None, None) => "the run made no rows to delete".to_string(),
    }
}
