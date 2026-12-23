//! `chap-devops models dev [DIR]`: run a chapkit model from its checkout with
//! `uv run`, in the foreground, registered with the chap-core of the
//! deployment. No image is built.
//!
//! The model registers itself, as in a container, so this command only sets
//! the environment that chapkit reads, waits for the registration, and makes
//! the configured model. See `docs/use-cases/model-on-host.md`.

use crate::api::Api;
use crate::cli::ModelsDevArgs;
use crate::commands::Ctx;
use crate::commands::chapkit::serve;
use crate::components::HOST_GATEWAY;
use crate::configs::sync as rules;
use crate::error::{ChapError, Result};
use crate::interrupt;
use crate::output::{self, Level, Report};
use crate::project::Project;
use crate::status::{RegisteredService, RevisionProblem, RevisionWarning};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

mod checkout;
mod port;

use checkout::{find_app, warn_about};
use port::Port;

/// How long to wait between two checks.
const POLL: Duration = Duration::from_secs(1);

/// The same once the model is ready, to see the new version of a reload.
const RELOAD_POLL: Duration = Duration::from_secs(5);

/// How long the model may take to answer before chap-devops says so. The first
/// `uv run` in a checkout installs the dependencies.
const SLOW_START: Duration = Duration::from_secs(120);

/// How long the registration may take after the model answers.
const SLOW_REGISTRATION: Duration = Duration::from_secs(20);

/// Where a chapkit service describes itself.
const INFO_PATH: &str = "/api/v1/info";

/// What `models dev` did, and the shape of its `--json`.
#[derive(Debug, serde::Serialize)]
struct DevReport {
    dir: String,
    app: String,
    url: String,
    /// `null` when the model stopped before it answered.
    service_id: Option<String>,
    /// Whether chap-core had a registration of it while it ran.
    registered: bool,
}

/// Run the model until it stops or Ctrl-C.
pub fn run(ctx: &Ctx, args: &ModelsDevArgs) -> Result<()> {
    let project = ctx.project()?;
    crate::components::require_chap_core(&project.state.components, "`chap-devops models dev`")?;
    let dir = std::fs::canonicalize(&args.dir).map_err(|_| {
        ChapError::Usage(format!(
            "{} does not exist; give the checkout of a chapkit model",
            args.dir.display()
        ))
    })?;
    let app = match &args.app {
        Some(app) => app.clone(),
        None => find_app(&dir).map_err(ChapError::Usage)?,
    };
    // A port that was asked for is held at once; a free one is picked after
    // the install.
    let asked = match args.port {
        Some(_) => Some(Port::pick(&project, args.port)?),
        None => None,
    };
    let api = Api::new(
        &project.api_url(),
        crate::api::token_for(Some(&project.dir)),
        crate::api::DEFAULT_TIMEOUT,
    );
    // Before the model starts: it registers once, and gives up when chap-core
    // does not answer.
    rules::registered_services(&api).map_err(|err| {
        err.context(format!(
            "chap-core does not answer at {}, and the model must register with it; run \
             `chap-devops up --wait` first",
            api.base()
        ))
    })?;

    warn_about(&dir);
    let host = match &project.state.components.chap_core_external {
        Some(external) => external.models_host.as_str(),
        None => HOST_GATEWAY,
    };
    interrupt::install();
    // On its own, and before the port is picked: the first install takes
    // minutes, and another program could take a free port in that time.
    output::notice(&format!(
        "installing the dependencies of {} with uv",
        dir.display()
    ));
    let mut install = Command::new("uv");
    install
        .args(["run", "python", "--version"])
        .current_dir(&dir)
        .stdout(std::process::Stdio::null());
    let code = until_stopped(start(&mut install)?, &mut || POLL)?;
    if interrupt::requested() {
        return ctx
            .out
            .report_ok(&serde_json::json!({ "registered": false }), |lines| {
                lines.info("stopped before the model started");
            });
    }
    if code != 0 {
        return Err(ChapError::Exited {
            command: "uv",
            code,
            next: "its own message is above; if a package does not build, set the Python version \
                   of the model, such as `UV_PYTHON=3.13`, and run this again"
                .to_string(),
        }
        .into());
    }

    let held = match asked {
        Some(port) => port,
        None => Port::pick(&project, None)?,
    };
    let port = held.number;
    let mut command = Command::new("uv");
    command
        .args(uv_args(&app, port, args.reload))
        .current_dir(&dir)
        .envs(environment(&project.api_url(), host, port));
    if let Some(revision) = serve::git_revision(&dir) {
        command.env("GIT_REVISION", revision.commit);
    }
    if let Some(key) = serve::registration_key(&project) {
        command.env(crate::auth::REGISTRATION_KEY_ENV_VAR, key);
    }
    if ctx.out.json {
        // stdout is the report, so the log of the model goes to stderr.
        command.stdout(std::io::stderr());
    }

    let url = format!("http://localhost:{port}");
    output::notice(&format!(
        "starting {app} of {} on {url}; the logs follow, and Ctrl-C stops it",
        dir.display()
    ));
    let running = start(&mut command)?;
    let mut watch = Watch {
        ctx,
        project: &project,
        api,
        url: url.clone(),
        registered_url: format!("http://{host}:{port}"),
        reload: args.reload,
        since: Instant::now(),
        slow: false,
        service_id: None,
        version: None,
    };
    let code = until_stopped(running, &mut || watch.step())?;

    if code != 0 && !interrupt::requested() {
        return Err(ChapError::Exited {
            command: "uv run",
            code,
            next: "its own message is above".to_string(),
        }
        .into());
    }
    let report = DevReport {
        dir: dir.display().to_string(),
        app,
        url,
        registered: watch.version.is_some(),
        service_id: watch.service_id,
    };
    ctx.out.report_ok(&report, |lines| {
        lines.info(format!(
            "stopped {} on {}",
            report.service_id.as_deref().unwrap_or("the model"),
            report.url
        ));
    })
}

/// The `uv` process. It never outlives this command.
struct Running(Child);

impl Running {
    /// Ask the model to stop, so that it takes back its registration. `uv`
    /// passes SIGTERM on to it.
    fn stop(&mut self) {
        #[cfg(unix)]
        let asked = Command::new("kill")
            .args(["-TERM", &self.0.id().to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        #[cfg(not(unix))]
        let asked = false;
        if !asked {
            let _ = self.0.kill();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            self.stop();
            let _ = self.0.wait();
        }
    }
}

/// Start `uv`, and name the way out when it is not there.
fn start(command: &mut Command) -> Result<Running> {
    match command.spawn() {
        Ok(child) => Ok(Running(child)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(anyhow::anyhow!(
            "`uv` was not found on PATH; install it (https://docs.astral.sh/uv/), or build an \
             image of the model and use `chap-devops models add`"
        )),
        Err(err) => Err(anyhow::anyhow!("could not run `uv`: {err}")),
    }
}

/// The command that stops the container of a model and leaves it enabled.
fn stop_command(service: &str) -> String {
    format!("chap-devops docker run -- stop {service}")
}

/// Wait for the process to end; the result is its exit code. `look` runs
/// while it does, and says how long to wait until its next run.
fn until_stopped(mut running: Running, look: &mut dyn FnMut() -> Duration) -> Result<i32> {
    let mut stopping = false;
    let mut next = Instant::now();
    loop {
        if let Some(status) = running
            .0
            .try_wait()
            .map_err(|e| anyhow::anyhow!("waiting for uv: {e}"))?
        {
            return Ok(status.code().unwrap_or(interrupt::EXIT_CODE));
        }
        if interrupt::requested() {
            // A Ctrl-C in a terminal reaches the model too, but a signal to
            // chap-devops alone does not.
            if !stopping {
                stopping = true;
                running.stop();
            }
        } else if Instant::now() >= next {
            next = Instant::now() + look();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// What is known of the model while it runs.
struct Watch<'a> {
    ctx: &'a Ctx,
    project: &'a Project,
    api: Api,
    /// Where this machine reaches the model.
    url: String,
    /// The address it registers under, which is where chap-core calls it.
    registered_url: String,
    reload: bool,
    /// When the step it is in now started.
    since: Instant,
    /// Whether this step was reported as slow.
    slow: bool,
    /// Known once the model answers.
    service_id: Option<String>,
    /// The version chap-core has, once it is registered.
    version: Option<String>,
}

impl Watch<'_> {
    /// One look: does the model answer, is it registered, is it configured.
    /// The result is how long to wait until the next one.
    fn step(&mut self) -> Duration {
        self.look();
        match self.version {
            Some(_) => RELOAD_POLL,
            None => POLL,
        }
    }

    fn look(&mut self) {
        let Some(id) = self.service_id.clone() else {
            match crate::chapcore::get_raw(&format!("{}{INFO_PATH}", self.url), POLL)
                .ok()
                .and_then(|body| service_id(&body))
            {
                Some(id) => {
                    self.warn_when_enabled(&id);
                    self.service_id = Some(id);
                    self.since = Instant::now();
                    self.slow = false;
                }
                None => self.warn_when_slow(
                    SLOW_START,
                    format!(
                        "the model does not answer at {} yet; read the logs above",
                        self.url
                    ),
                ),
            }
            return;
        };
        if self.version.is_some() && !self.reload {
            return;
        }
        let services = rules::registered_services(&self.api).unwrap_or_default();
        match registration(&services, &id, &self.registered_url) {
            Some(service) if self.version.as_ref() != Some(&service.version) => {
                self.version = Some(service.version.clone());
                self.configure(&id, &service.version);
            }
            None if self.version.is_none() => self.warn_when_slow(
                SLOW_REGISTRATION,
                format!(
                    "{id} answers at {}, but it is not registered with chap-core at {}; read the \
                     `registration` lines in the logs above",
                    self.url,
                    self.api.base()
                ),
            ),
            _ => {}
        }
    }

    fn warn_when_slow(&mut self, limit: Duration, message: String) {
        if !self.slow && self.since.elapsed() > limit {
            self.slow = true;
            output::warn(&message);
        }
    }

    /// chap-core keeps one registration for each service id.
    fn warn_when_enabled(&self, id: &str) {
        if let Some(model) = self.enabled_as(id) {
            output::warn(&format!(
                "this deployment enables {model} with the same service id, {id}; chap-core uses \
                 the one that registered last, so run `{}` while you develop",
                stop_command(id)
            ));
        }
    }

    fn enabled_as(&self, id: &str) -> Option<&String> {
        let models = &self.project.state.models;
        models
            .iter()
            .find_map(|(name, model)| (model.service_id == id).then_some(name))
    }

    /// Make the configured model of this version, and say what to run next.
    fn configure(&self, id: &str, version: &str) {
        let target = rules::Target {
            id: self.enabled_as(id).map_or(id, String::as_str).to_string(),
            service_id: id.to_string(),
            managed: false,
        };
        let mut lines = Report::default();
        let ready = match crate::commands::configs::sync::step(self.ctx, self.project, &[target]) {
            Ok(outcomes) => {
                rules::folded_lines(&outcomes, false, &mut lines);
                !rules::any_failed(&outcomes)
            }
            Err(err) => {
                lines.warning(format!(
                    "could not check the configured models of {id}: {err}; run `chap-devops models \
                     configs sync {id}`"
                ));
                false
            }
        };
        let refused = ready && self.refused(id);
        if refused {
            lines.warning(crate::status::revision_line(&RevisionWarning {
                id: id.to_string(),
                version: version.to_string(),
                problem: RevisionProblem::RevisionMismatch,
                managed: false,
            }));
        }
        if ready && !refused {
            lines.info(format!(
                "{id} {version} is ready in chap-core; run `chap-devops models test {id} \
                 --backtest` in another terminal to test it"
            ));
        }
        for message in lines.messages() {
            match message.level {
                Level::Warning => output::warn(&message.text),
                _ => output::notice(&message.text),
            }
        }
    }

    /// Whether chap-core refuses to run the model, because it stored the
    /// template of this version from another commit.
    fn refused(&self, id: &str) -> bool {
        let Ok(listed) = self.api.get_json(rules::CONFIGURED_MODELS_PATH) else {
            return false;
        };
        crate::status::revision_mismatch(&crate::modeltest::configured_models(&listed), id)
    }
}

/// The registration of this process: another one of the same service id has
/// another address.
fn registration<'a>(
    services: &'a [RegisteredService],
    id: &str,
    url: &str,
) -> Option<&'a RegisteredService> {
    services
        .iter()
        .find(|service| service.id == id && service.url.trim_end_matches('/') == url)
}

/// The service id in the answer of [`INFO_PATH`].
fn service_id(body: &str) -> Option<String> {
    let info: serde_json::Value = serde_json::from_str(body).ok()?;
    info["id"].as_str().map(str::to_string)
}

/// The arguments of `uv`. The model listens on every address, because a call
/// from a container does not arrive on the loopback on Linux.
fn uv_args(app: &str, port: u16, reload: bool) -> Vec<String> {
    let port = port.to_string();
    let mut args = vec!["run", "uvicorn", app, "--host", "0.0.0.0", "--port", &port];
    if reload {
        args.push("--reload");
    }
    args.into_iter().map(str::to_string).collect()
}

/// Where chapkit registers the model, and the address it gives chap-core.
fn environment(chap_core: &str, host: &str, port: u16) -> [(&'static str, String); 3] {
    [
        (
            "SERVICEKIT_ORCHESTRATOR_URL",
            format!("{chap_core}{}/$register", crate::status::SERVICES_PATH),
        ),
        ("SERVICEKIT_HOST", host.to_string()),
        ("SERVICEKIT_PORT", port.to_string()),
    ]
}

#[cfg(test)]
mod tests;
