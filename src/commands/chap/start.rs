//! The one model a run needs, started without chap-core.
//!
//! `chap eval` talks to a chapkit model over HTTP and needs nothing else of a
//! deployment: no database, no API, no worker. So the model is started on its
//! own, with `--no-deps`, rather than with `chap-devops up`.

use super::model::Found;
use super::place::Place;
use super::{plan, pull};
use crate::cli::{ChapArgs, ModelRunArgs, PortArg};
use crate::commands::Ctx;
use crate::docker;
use crate::error::{ChapError, Result};
use crate::project::Project;
use crate::{interrupt, output};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long to wait between two asks of a model that is starting.
const POLL: Duration = Duration::from_secs(2);

/// A model of a deployment or group: its id and its compose service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Model {
    pub(super) id: String,
    pub(super) service: String,
}

impl Model {
    /// The URL chap reaches it at, on the compose network.
    pub(super) fn url(&self) -> String {
        format!("http://{}:{}", self.service, plan::MODEL_PORT)
    }
}

/// What a run started.
enum Started {
    /// A service of a deployment or group, started with `--no-deps`.
    Service {
        project: Box<Project>,
        files: Vec<PathBuf>,
        /// Whether `project` is a deployment, and not a group.
        deployment: bool,
    },
    /// A marketplace model, enabled in the `chap-devops run` group at `dir`.
    Group { dir: PathBuf },
}

/// The model that a run started, from just before its start to the end of the
/// run.
///
/// Drop stops the model when `--stop` asks for it, and else says that it keeps
/// running. So this happens on each way out of the run: its end, an error, a
/// model that does not answer, and a signal. A model that ran before the run
/// has no guard.
pub(super) struct Guard<'a> {
    ctx: &'a Ctx,
    stop: bool,
    model: Model,
    started: Started,
    /// Whether the model answered.
    answered: bool,
    /// Whether another command turned out to have started the model.
    not_ours: bool,
}

impl<'a> Guard<'a> {
    fn new(ctx: &'a Ctx, stop: bool, model: Model, started: Started) -> Guard<'a> {
        let guard = Guard {
            ctx,
            stop,
            model,
            started,
            answered: false,
            not_ours: false,
        };
        interrupt::install();
        interrupt::set_left_behind(Some(format!(
            "{} may still run; {} stops it",
            guard.name(),
            guard.way_to_stop()
        )));
        guard
    }

    /// Record that the model answered.
    pub(super) fn answered(&mut self) {
        self.answered = true;
    }

    /// How the messages name the model: the service in a deployment, whose
    /// commands take that, and else the id.
    fn name(&self) -> &str {
        match &self.started {
            Started::Service {
                deployment: true, ..
            } => &self.model.service,
            _ => &self.model.id,
        }
    }

    /// The command that stops the model later.
    fn way_to_stop(&self) -> String {
        match &self.started {
            Started::Service {
                project,
                deployment: true,
                ..
            } => format!(
                "`chap-devops -C {} docker run -- stop {}`",
                project.dir.display(),
                self.model.service
            ),
            _ => format!("`chap-devops stop {}`", self.model.id),
        }
    }

    /// Whether the start got as far as a model that runs.
    fn runs(&self) -> bool {
        match &self.started {
            Started::Service { project, .. } => {
                docker::running_services(project).contains(&self.model.service)
            }
            Started::Group { dir } => self.enabled_in(dir).is_some_and(|(project, model)| {
                docker::running_services(&project).contains(&model.service)
            }),
        }
    }

    /// The group at `dir`, when it has the model: a start that failed or was
    /// interrupted takes the model out again.
    fn enabled_in(&self, dir: &Path) -> Option<(Project, Model)> {
        let project = Project::load(dir).ok()?;
        let model = model_in(&project, Some(&self.model.id), None)?;
        Some((project, model))
    }

    /// Stop the model. Best-effort: one that does not stop is a warning,
    /// because the run itself is done.
    fn stop(&self, lines: &mut output::Report) {
        let name = self.name();
        let failed = match &self.started {
            Started::Service { project, files, .. } => {
                let args = ["stop", &self.model.service].map(str::to_string);
                match docker::compose_output_with(project, files, &args) {
                    Ok((0, _, _)) => None,
                    Ok((code, _, _)) => Some(format!("docker compose exited with status {code}")),
                    Err(err) => Some(format!("{err:#}")),
                }
            }
            Started::Group { dir } if self.enabled_in(dir).is_none() => return,
            Started::Group { dir } => crate::commands::run::stop_in(self.ctx, dir, name, false)
                .err()
                .map(|err| format!("{err:#}")),
        };
        match failed {
            Some(why) => lines.warning(format!(
                "{name} did not stop: {why}; {} stops it",
                self.way_to_stop()
            )),
            // The stop of a group removes the container, and its log with it.
            None if !self.answered && matches!(self.started, Started::Group { .. }) => {
                lines.info(format!(
                    "stopped {name}, as --stop asked, and removed its container; run this again \
                     without --stop to keep its log"
                ))
            }
            None => lines.info(format!("stopped {name}, as --stop asked")),
        };
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        let _ = self.ctx.out.report_stderr(|lines| {
            if self.not_ours {
                return;
            }
            if self.stop {
                self.stop(lines);
            } else if self.answered || self.runs() {
                lines.info(format!(
                    "{} keeps running for the next run; {} stops it, and `--stop` stops it after \
                     a run",
                    self.name(),
                    self.way_to_stop()
                ));
            }
        });
        interrupt::set_left_behind(None);
    }
}

/// Start the model that the run needs, when it does not run, and give it back
/// with the guard of what this started.
pub(super) fn start<'a>(
    ctx: &'a Ctx,
    args: &ChapArgs,
    found: Found,
    place: &Place,
) -> Result<(Model, Option<Guard<'a>>)> {
    match found {
        Found::Known(model) => {
            let project = place.project.clone().expect("the model was found in it");
            if docker::running_services(&project).contains(&model.service) {
                return Ok((model, None));
            }
            output::notice(&format!(
                "starting {} for this run, without chap-core",
                model.service
            ));
            let files = start_files(&project, &model)?;
            interrupt::install();
            pull_service(ctx, &project, &model, &files)?;
            let guard = Guard::new(
                ctx,
                args.stop,
                model.clone(),
                Started::Service {
                    project: Box::new(project.clone()),
                    files: files.clone(),
                    deployment: place.deployment.is_some(),
                },
            );
            start_service(&project, &model, &files)?;
            Ok((model, Some(guard)))
        }
        Found::Marketplace(id) => {
            let run = ModelRunArgs {
                source: id.clone(),
                port: "auto".parse::<PortArg>().map_err(|e| anyhow::anyhow!(e))?,
                bind: None,
                id: None,
                group: args.group.clone(),
                allow_starter: false,
                no_wait: false,
                attach: false,
                rm: false,
                chap_core: None,
                models_host: None,
                timeout: args.timeout,
                // A model id, which the marketplace lists, so nothing to ask.
                yes: false,
            };
            let mut guard = Guard::new(
                ctx,
                args.stop,
                Model {
                    // Not known before the start enables the model.
                    service: String::new(),
                    id,
                },
                Started::Group {
                    dir: crate::commands::run::target(ctx, args.group.as_deref())?.dir,
                },
            );
            let group = crate::commands::run::start_quietly(ctx, &run)?;
            let model = Project::load(&group.dir)
                .ok()
                .and_then(|project| model_in(&project, Some(&group.id), None))
                .ok_or_else(|| {
                    anyhow::anyhow!("{} is not in the group it was started in", group.id)
                })?;
            guard.model = model.clone();
            guard.not_ours = !group.enabled;
            Ok((model, group.enabled.then_some(guard)))
        }
    }
}

/// The model of `project` that `id` (an id or a service id) or `host` (the
/// host of a URL) names.
pub(super) fn model_in(project: &Project, id: Option<&str>, host: Option<&str>) -> Option<Model> {
    project
        .state
        .models
        .iter()
        .find(|(key, model)| {
            id.is_some_and(|id| id == key.as_str() || id == model.service_id)
                || host.is_some_and(|host| host.eq_ignore_ascii_case(&model.service_id))
        })
        .map(|(key, model)| Model {
            id: key.clone(),
            service: model.service_id.clone(),
        })
}

/// The compose files, besides the project's own, for a start of `model`
/// without chap-core.
///
/// In a deployment whose own chap-core is on, one takes the model's
/// environment away, so it does not try to register with a chap-core that does
/// not run. The container then differs from what `chap-devops up` renders, and
/// `chap-devops up` recreates it later, registered.
fn start_files(project: &Project, model: &Model) -> Result<Vec<PathBuf>> {
    let components = &project.state.components;
    if !components.chap_core.enabled || components.chap_core_external.is_some() {
        return Ok(Vec::new());
    }
    let name = project
        .compose_project_name()
        .unwrap_or_else(|| "chap-devops".to_string());
    let file = crate::paths::data_dir()
        .join("chap")
        .join(format!("compose.{name}.{}.yml", model.service));
    let body = format!(
        "# Written by `chap-devops chap` for one start of {} without chap-core.\n\
         services:\n  {}:\n    environment: !reset {{}}\n",
        model.service, model.service
    );
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| anyhow::anyhow!("creating {}: {e}", dir.display()))?;
    }
    std::fs::write(&file, body).map_err(|e| anyhow::anyhow!("writing {}: {e}", file.display()))?;
    Ok(vec![file])
}

/// Pull the model's image when this docker does not have it.
///
/// A model image is 1 to 7 GB. That is minutes, so it is said, and compose's
/// progress is shown, rather than a quiet wait that looks like a hang.
fn pull_service(ctx: &Ctx, project: &Project, model: &Model, files: &[PathBuf]) -> Result<()> {
    let images = docker::service_images(project);
    let Some(image) = images.get(&model.service) else {
        return Ok(());
    };
    pull::refuse_offline(ctx, image)?;
    if docker::image_is_local(image) {
        return Ok(());
    }
    output::notice(&format!(
        "pulling {image} first; a model image is 1 to 7 GB, so this can take some minutes"
    ));
    let pull = ["pull", &model.service].map(str::to_string);
    let piped = docker::run_compose_teed_with(project, files, &pull)?;
    interrupt::check("chap was not started")?;
    if piped.code != 0 {
        return Err(
            anyhow::Error::from(ChapError::DockerFailed(piped.code)).context(format!(
                "{image} could not be pulled; its message is above, and `chap-devops doctor` checks \
                 the connection to the registry"
            )),
        );
    }
    Ok(())
}

/// Start `model` in `project` without chap-core: its init container, then
/// the service, both with `--no-deps`.
fn start_service(project: &Project, model: &Model, files: &[PathBuf]) -> Result<()> {
    let init = format!("{}-init", model.service);
    let has_init = docker::config_services(project)
        .map(|services| services.contains(&init))
        .unwrap_or(true);
    let mut steps: Vec<Vec<String>> = Vec::new();
    if has_init {
        steps.push(["up", "--no-deps", &init].map(str::to_string).to_vec());
    }
    steps.push(
        ["up", "-d", "--no-deps", &model.service]
            .map(str::to_string)
            .to_vec(),
    );
    // Quiet unless it fails: compose's progress is not what the person
    // asked for, and its reason is what they need when it does fail.
    for step in steps {
        let (code, _, stderr) = docker::compose_output_with(project, files, &step)?;
        interrupt::check("chap was not started")?;
        if code != 0 {
            let said = stderr
                .lines()
                .map(str::trim)
                .rfind(|line| !line.is_empty())
                .unwrap_or("compose said nothing")
                .to_string();
            return Err(
                anyhow::Error::from(ChapError::DockerFailed(code)).context(format!(
                    "{} did not start ({said}); `chap-devops -C {} logs {}` shows its log",
                    model.service,
                    project.dir.display(),
                    model.service
                )),
            );
        }
    }
    Ok(())
}

/// Ask `url` until it answers, `timeout` runs out, or a signal asks to stop.
pub(super) fn wait_for(image: &str, network: Option<&str>, url: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if docker::chapkit_answers(image, network, url) {
            return true;
        }
        if Instant::now() >= deadline || interrupt::requested() {
            return false;
        }
        std::thread::sleep(POLL);
    }
}
