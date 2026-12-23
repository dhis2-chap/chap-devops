//! `chap-devops restart --api-workers N`: set how many API worker processes
//! chap-core runs.
//!
//! The number is `CHAP_API_WORKERS` in `.env`, which the `chap` service gets
//! as `WEB_CONCURRENCY`. Setting it writes that one line and recreates only
//! the `chap` service: the worker, the database and the models keep
//! running. The report gives the processes that run, counted with
//! `docker compose top`, not the setting.

use crate::api::Api;
use crate::commands::Ctx;
use crate::error::{ChapError, Result};
use crate::project::{
    API_WORKERS_ENV_VAR, BASE_COMPOSE, ComposeSource, ENV_FILE, Project, StateLock,
};
use std::time::{Duration, Instant};

/// How long `chap` may take to answer again after it was recreated.
const READY_TIMEOUT: Duration = Duration::from_secs(180);

/// What [`set_workers`] did, and how many API workers run then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Set {
    pub running: usize,
    /// `CHAP_API_WORKERS` in `.env` got another value.
    pub wrote: bool,
    /// `chap` was recreated.
    pub recreated: bool,
}

/// `chap-devops restart --api-workers N`.
pub fn run(ctx: &Ctx, count: u32) -> Result<()> {
    let project = ctx.project()?;
    crate::components::require_chap_core(
        &project.state.components,
        "`chap-devops restart --api-workers`",
    )?;
    check(&project, count)?;
    require_running(&project)?;
    let set = set_workers(ctx, &project, count)?;
    let value = serde_json::json!({
        "api_workers": count,
        "running": set.running,
        "recreated": set.recreated,
    });
    ctx.out.report(&value, |lines| {
        lines.info(set_line(&set, count));
        if set.running != count as usize {
            lines.warning(format!(
                "chap-core runs {} API workers, not {count}; `chap-devops logs chap` shows why",
                set.running
            ));
        }
    })
}

/// The line for what [`set_workers`] did.
fn set_line(set: &Set, count: u32) -> String {
    let runs = format!("{} API worker{}", set.running, plural(set.running));
    match (set.recreated, set.wrote) {
        (false, _) => format!("chap-core already runs {runs}; nothing changed"),
        (true, false) => format!("chap-core runs {runs}; recreated only `chap`"),
        (true, true) => format!(
            "chap-core runs {runs}; set {API_WORKERS_ENV_VAR}={count} in `{ENV_FILE}` and \
             recreated only `chap`"
        ),
    }
}

/// Refuse when `chap` does not run: `--no-deps` would start it without its
/// database. A docker that cannot answer refuses in its own words later.
pub fn require_running(project: &Project) -> Result<()> {
    let service = crate::compose::API_SERVICE;
    match crate::docker::running_containers(project) {
        Some(containers) if !containers.iter().any(|c| c.service == service) => {
            Err(anyhow::anyhow!(
                "`{service}` is not running, so its API workers cannot change; start it with \
                 `chap-devops up`"
            ))
        }
        _ => Ok(()),
    }
}

pub fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// `CHAP_API_WORKERS` in `.env`, or 1.
pub fn configured(project: &Project) -> u32 {
    std::fs::read_to_string(project.dir.join(ENV_FILE))
        .ok()
        .and_then(|body| crate::dotenv::non_empty(&body, API_WORKERS_ENV_VAR))
        .and_then(|v| v.parse().ok())
        .unwrap_or(1)
}

/// The API worker processes that run now, or `None` when chap-core does
/// not run or docker cannot say.
pub fn running(project: &Project) -> Option<usize> {
    let args = ["top", "chap"].map(str::to_string);
    match crate::docker::compose_output(project, &args) {
        Ok((0, text, _)) => crate::commands::bench::server::workers(&text, "chap"),
        _ => None,
    }
}

/// The last chap-core release that cannot run more than one API worker.
const LAST_WITH_ONE: &str = "v2.7.0";

/// Whether this chap-core can run more than one API worker, which needs one
/// newer than [`LAST_WITH_ONE`].
///
/// That release is the last one whose own compose file does not map
/// `WEB_CONCURRENCY` (CLIM-1809), so the file answers without the network, for
/// a moving tag too. The file built into this binary says nothing about the
/// tag that runs, so there the tag answers, and a moving tag is a newer one.
pub fn supported(project: &Project) -> bool {
    if project.state.chap_compose_source == ComposeSource::Embedded {
        let tag = &project.state.chap_image_tag;
        return crate::chapcore::release_version(tag).is_none()
            || crate::chapcore::is_newer(tag, LAST_WITH_ONE);
    }
    std::fs::read_to_string(project.dir.join(BASE_COMPOSE))
        .map_or(true, |text| text.contains("WEB_CONCURRENCY"))
}

/// Refuse a `count` that this chap-core cannot run, as `chap-devops doctor`
/// checks.
pub fn check(project: &Project, count: u32) -> Result<()> {
    if count == 0 {
        return Err(ChapError::Usage("give `--api-workers` a number of 1 or more".into()).into());
    }
    let line = format!("{API_WORKERS_ENV_VAR}={count}\n");
    let (status, _, next) =
        crate::commands::doctor::api_workers_verdict(Some(&line), supported(project));
    if status != crate::commands::doctor::Status::Ok {
        return Err(anyhow::anyhow!(
            "this chap-core is {LAST_WITH_ONE} or older, and {count} API workers would share database \
             connections; {}",
            next.unwrap_or_default()
        ));
    }
    Ok(())
}

/// Set the API workers to `count`, recreate `chap` and wait until it answers.
/// Does nothing when chap-core already runs `count` of them.
pub fn set_workers(ctx: &Ctx, project: &Project, count: u32) -> Result<Set> {
    check(project, count)?;
    if configured(project) == count
        && let Some(running) = running(project)
        && running == count as usize
    {
        return Ok(Set {
            running,
            wrote: false,
            recreated: false,
        });
    }
    let wrote = write_count(project, count)?;

    crate::output::notice(&format!(
        "recreating `chap` with {count} API worker{}",
        plural(count as usize)
    ));
    recreate(ctx, project)?;
    let running = running(project).ok_or_else(|| {
        anyhow::anyhow!("chap-core answers, but docker did not say how many API workers run; run `chap-devops doctor`")
    })?;
    Ok(Set {
        running,
        wrote,
        recreated: true,
    })
}

/// Set `CHAP_API_WORKERS` in `.env`, under the lock of the deployment, and
/// say whether that changed the file.
fn write_count(project: &Project, count: u32) -> Result<bool> {
    let _lock = StateLock::acquire(&project.dir)?;
    let path = project.dir.join(ENV_FILE);
    let body = std::fs::read_to_string(&path).map_err(|e| {
        anyhow::anyhow!(
            "could not read `{}` ({e}); `--api-workers` writes {API_WORKERS_ENV_VAR} there",
            path.display()
        )
    })?;
    let mut lines: Vec<String> = body.lines().map(str::to_string).collect();
    if crate::dotenv::set(&mut lines, API_WORKERS_ENV_VAR, &count.to_string())
        == crate::dotenv::Wrote::Absent
    {
        lines.push(format!("{API_WORKERS_ENV_VAR}={count}"));
    }
    let new = crate::dotenv::join(&lines);
    if new == body {
        return Ok(false);
    }
    crate::dotenv::write(&path, &new)?;
    Ok(true)
}

/// Recreate `chap` alone, and wait until it answers.
fn recreate(ctx: &Ctx, project: &Project) -> Result<()> {
    let args = ["up", "-d", "--no-deps", "--force-recreate", "chap"].map(str::to_string);
    match crate::docker::compose_output(project, &args) {
        Ok((0, _, _)) => {}
        Ok((_, _, err)) => {
            return Err(anyhow::anyhow!(
                "docker compose could not recreate `chap`: {}; run `chap-devops up`",
                err.lines().last().unwrap_or("no reason given")
            ));
        }
        Err(e) => return Err(e),
    }

    let api = Api::new(
        &project.api_url(),
        crate::api::token_for(Some(&project.dir)),
        Duration::from_secs(5),
    );
    let started = Instant::now();
    ctx.out
        .verbose(&format!("waiting for chap-core at {}", api.base()));
    loop {
        if matches!(api.send("GET", "/health", None), Ok(a) if a.is_success()) {
            return Ok(());
        }
        if started.elapsed() >= READY_TIMEOUT {
            return Err(anyhow::anyhow!(
                "chap-core did not answer {} s after `chap` was recreated; `chap-devops logs chap` shows why",
                READY_TIMEOUT.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
