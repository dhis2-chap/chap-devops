//! Holding a running service still while its data volume is read, and
//! asking Docker what is running at most once per run.

use crate::backup;
use crate::docker;
use crate::interrupt;
use crate::output;
use crate::project::Project;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// `docker compose ps`, asked at most once per run and only when something
/// needs to know.
///
/// Three parts of a backup do: the database dump refuses without a postgres,
/// and both volume captures pause whatever is running while they read. A run
/// that captures none of them asks Docker nothing at all, which is what makes
/// `--no-db --no-models --no-components` work on a machine with no Docker.
pub(super) struct Running<'a> {
    project: &'a Project,
    asked: Option<std::result::Result<Vec<docker::Container>, String>>,
    /// The services this run held still and let go again.
    pub(super) resumed: Vec<String>,
    /// The services this run held still and could not let go: each one has
    /// had a warning that names the command that does it.
    pub(super) stuck: Vec<String>,
    /// The resumed services that were healthy before they were held still.
    awaited: BTreeSet<String>,
    /// The warnings printed while the run went on, for the `--json` report.
    pub(super) warned: Vec<String>,
}

impl<'a> Running<'a> {
    pub(super) fn new(project: &'a Project) -> Running<'a> {
        Running {
            project,
            asked: None,
            resumed: Vec::new(),
            stuck: Vec::new(),
            awaited: BTreeSet::new(),
            warned: Vec::new(),
        }
    }

    /// Whether `service` runs, or why docker did not say. A service that runs
    /// and is taken for a stopped one is read while it writes, so the two are
    /// not the same answer.
    pub(super) fn has(&mut self, service: &str) -> std::result::Result<bool, String> {
        let project = self.project;
        self.asked
            .get_or_insert_with(|| {
                docker::running_containers_or_why(project).map_err(|why| why.to_string())
            })
            .as_ref()
            .map(|up| docker::running_of(up).contains(service))
            .map_err(Clone::clone)
    }

    /// Note that `service` runs again after it was held still.
    fn resumed(&mut self, service: &str) {
        self.resumed.push(service.to_string());
        if let Some(Ok(before)) = &self.asked
            && healthy_of(before).contains(service)
        {
            self.awaited.insert(service.to_string());
        }
    }

    /// Wait until each resumed service that was healthy before is healthy
    /// again.
    ///
    /// Docker marks a paused container unhealthy, and it stays so until its
    /// next health check. A `chap-devops up` in that time ends with
    /// `dependency failed to start`, although nothing is wrong. Never an
    /// error: the archive is written by then, so Ctrl-C ends only the wait.
    pub(super) fn wait_until_healthy(&mut self) {
        if let Some(warning) = await_health(self.project, std::mem::take(&mut self.awaited)) {
            self.warn(warning);
        }
    }

    /// Print a warning now, because the reader has to see it before the run
    /// goes on, and keep it for the report.
    pub(super) fn warn(&mut self, text: String) {
        output::warn(&text);
        self.warned.push(text);
    }
}

/// Wait for the health checks of `services`, which an earlier run left paused
/// and `chap-devops up` just resumed. Whether each one was healthy before the pause is
/// not known, so every one that docker marks unhealthy now counts.
pub(crate) fn wait_after_resume(project: &Project, services: &[String]) {
    let unhealthy: BTreeSet<String> = docker::running_containers(project)
        .unwrap_or_default()
        .into_iter()
        .filter(|c| c.is_unhealthy() && services.contains(&c.service))
        .map(|c| c.service)
        .collect();
    if let Some(warning) = await_health(project, unhealthy) {
        output::warn(&warning);
    }
}

/// Wait until docker calls each of `services` healthy. Gives back the warning
/// for the ones it did not in time.
fn await_health(project: &Project, services: BTreeSet<String>) -> Option<String> {
    let left = wait_for_health(
        services,
        HEALTH_LIMIT,
        HEALTH_POLL,
        || docker::running_containers(project).map(|up| healthy_of(&up)),
        interrupt::requested,
    );
    if left.is_empty() {
        return None;
    }
    let names = joined(&left);
    let why = match interrupt::requested() {
        true => "was stopped by Ctrl-C".to_string(),
        false => format!("ended after {} s", HEALTH_LIMIT.as_secs()),
    };
    Some(format!(
        "the wait for {names} to be healthy again {why}; `chap-devops status` shows the state"
    ))
}

/// How long to wait for the health checks after a pause: two times the longest
/// interval between them, which is 30 seconds.
const HEALTH_LIMIT: Duration = Duration::from_secs(60);

/// How often to ask Docker for the health in that time.
const HEALTH_POLL: Duration = Duration::from_secs(1);

/// The services whose health check passes. One without a health check is not
/// among them.
fn healthy_of(containers: &[docker::Container]) -> BTreeSet<String> {
    containers
        .iter()
        .filter(|c| c.is_running() && c.health.eq_ignore_ascii_case("healthy"))
        .map(|c| c.service.clone())
        .collect()
}

/// Ask `healthy` until it names every one of `services`, for at most `limit`
/// or until `stop`. Gives back the ones it never named. `None` from
/// `healthy` is a Docker that did not answer, and is asked again.
pub(super) fn wait_for_health(
    mut services: BTreeSet<String>,
    limit: Duration,
    poll: Duration,
    mut healthy: impl FnMut() -> Option<BTreeSet<String>>,
    stop: impl Fn() -> bool,
) -> BTreeSet<String> {
    let started = Instant::now();
    let mut said = false;
    while !services.is_empty() && !stop() {
        if let Some(healthy) = healthy() {
            services.retain(|service| !healthy.contains(service));
        }
        if services.is_empty() || started.elapsed() >= limit {
            break;
        }
        if !said {
            said = true;
            output::notice(&format!(
                "waiting for the next health check of {}, which Docker marks unhealthy after the \
                 pause",
                joined(&services)
            ));
        }
        std::thread::sleep(poll);
    }
    services
}

fn joined(services: &BTreeSet<String>) -> String {
    let names: Vec<&str> = services.iter().map(String::as_str).collect();
    names.join(", ")
}

/// How long a service that is stopped for the copy has to end by itself.
const STOP_LIMIT_SECONDS: &str = "120";

/// Whether docker killed the stopped `service`, because it did not end in time.
fn was_killed(project: &Project, service: &str) -> bool {
    docker::all_containers(project)
        .unwrap_or_default()
        .iter()
        .any(|c| c.service == service && c.status.starts_with("Exited (137)"))
}

/// How a service was held still while its data volume was read.
#[derive(Debug, Clone, Copy)]
enum Held {
    /// `docker compose pause`: the processes are frozen, the container stays.
    Paused,
    /// `docker compose stop`, for a Docker with no pause, and for an OGS that
    /// has to release its store first.
    Stopped,
}

impl Held {
    fn verb(self) -> &'static str {
        match self {
            Held::Paused => "paused",
            Held::Stopped => "stopped",
        }
    }

    /// The compose command that lets the service go again.
    fn release(self) -> &'static str {
        match self {
            Held::Paused => "unpause",
            Held::Stopped => "start",
        }
    }
}

/// A running service held still for as long as its volume takes to read.
///
/// `docker compose pause` sends the container's processes `SIGSTOP`, so
/// nothing in it can write while tar reads - which is the whole point, because
/// a model keeps a live SQLite database in its data directory and tar has no
/// idea it is being written to. The service is always let go again, including
/// when the read fails: [`Drop`] releases whatever [`Quiesce::release`] has
/// not.
pub(super) struct Quiesce<'a> {
    project: &'a Project,
    service: String,
    held: Option<Held>,
    since: Instant,
}

impl<'a> Quiesce<'a> {
    /// Hold `service` still, when it is running.
    ///
    /// A service that is not running cannot write, so nothing is done and
    /// nothing is reported. Where `pause` is unsupported - Windows containers,
    /// some rootless setups - stopping the service is slower but just as
    /// still; where neither works the read goes ahead with a warning, because
    /// a backup of a possibly-torn volume beats no backup at all.
    pub(super) fn hold(running: &mut Running<'a>, service: &str, is_running: bool) -> Quiesce<'a> {
        let project = running.project;
        let mut held = None;
        if is_running {
            held = match compose_step(project, &["pause", service]) {
                Ok(()) => Some(Held::Paused),
                Err(pause) => match compose_step(project, &["stop", service]) {
                    Ok(()) => Some(Held::Stopped),
                    Err(stop) => {
                        running.warn(format!(
                            "{service} could not be held still, so its data is read while the \
                             service may be writing to it: {pause}; {stop}"
                        ));
                        None
                    }
                },
            };
        }
        Quiesce {
            project,
            service: service.to_string(),
            held,
            since: Instant::now(),
        }
    }

    /// Stop the running `service`, for data that a pause would copy in a state
    /// that the service refuses later.
    pub(super) fn stop(running: &mut Running<'a>, service: &str) -> Quiesce<'a> {
        let project = running.project;
        // OGS ends its current work before it releases the store, and compose
        // kills it after 10 s without this.
        let stop = ["stop", "--timeout", STOP_LIMIT_SECONDS, service];
        let mut stopped = compose_step(project, &stop);
        if stopped.is_err() && interrupt::requested() {
            // Ctrl-C ends the compose command, but docker goes on with the stop. So
            // wait for its end, to know that a start after it stays.
            stopped = compose_step(project, &stop);
        }
        let held = match stopped {
            Ok(()) => {
                if was_killed(project, service) {
                    running.warn(format!(
                        "{service} did not stop in {STOP_LIMIT_SECONDS} s and docker killed it, \
                         so it can refuse to start, here and after a restore; if `chap-devops logs \
                         {service}` says `holds the writer lease`, follow \
                         `docs/troubleshooting.md`"
                    ));
                }
                Some(Held::Stopped)
            }
            Err(why) => {
                running.warn(format!(
                    "{service} could not be stopped, so its data is read while the service may be \
                     writing to it: {why}"
                ));
                // Docker can have stopped it all the same.
                let _ = compose_step(project, &["start", service]);
                None
            }
        };
        Quiesce {
            project,
            service: service.to_string(),
            held,
            since: Instant::now(),
        }
    }

    /// [`Quiesce::release`], and a note in `running` of whether the service
    /// runs again: what a run that Ctrl-C stopped reports.
    pub(super) fn let_go(&mut self, running: &mut Running) -> Option<String> {
        if matches!(self.held, Some(Held::Stopped))
            && docker::running_containers(self.project)
                .is_some_and(|up| docker::running_of(&up).contains(self.service.as_str()))
        {
            running.warn(format!(
                "another command started {} while its data was read, so the copy can be damaged; \
                 run `chap-devops backup create` again",
                self.service
            ));
        }
        let (note, stuck) = self.release()?;
        match stuck {
            Some(why) => {
                running.warn(why);
                running.stuck.push(self.service.clone());
            }
            None => running.resumed(&self.service),
        }
        Some(note)
    }

    /// Let the service go, and say how long it was held (`paused for 1.4 s`)
    /// and, when it is still held, why.
    fn release(&mut self) -> Option<(String, Option<String>)> {
        let held = self.held.take()?;
        let note = quiesce_note(held.verb(), self.since.elapsed());
        let stuck = compose_step(self.project, &[held.release(), &self.service])
            .err()
            .map(|why| {
                format!(
                    "{} was {} for the backup and could not be started again: {why}; \
                     run `chap-devops docker run -- {} {}`",
                    self.service,
                    held.verb(),
                    held.release(),
                    self.service
                )
            });
        Some((note, stuck))
    }
}

impl Drop for Quiesce<'_> {
    fn drop(&mut self) {
        // Nothing to do when release() already ran; everything to do when the
        // read failed and the `?` went straight past it.
        if let Some((_, Some(why))) = self.release() {
            output::warn(&why);
        }
    }
}

/// How long a service was held still, for the manifest and the report.
pub(super) fn quiesce_note(verb: &str, held: Duration) -> String {
    format!("{verb} for {:.1} s", held.as_secs_f64())
}

/// Run a short `docker compose` command, saying what it said when it failed.
fn compose_step(project: &Project, args: &[&str]) -> std::result::Result<(), String> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
    match docker::compose_output(project, &args) {
        Ok((0, _, _)) => Ok(()),
        Ok((code, _, stderr)) => Err(format!(
            "`docker compose {}` exited {code}: {}",
            args.join(" "),
            backup::first_line(&stderr)
        )),
        Err(e) => Err(format!("`docker compose {}`: {e}", args.join(" "))),
    }
}
