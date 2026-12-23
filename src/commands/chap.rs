//! `chap-devops chap`: chap-core's own command line, run in a container.
//!
//! The current directory is mounted at the same path inside the container,
//! so the file arguments mean what they mean on the host and every file chap
//! writes is on the host after the run. The caches and the model runs live
//! under chap-devops's data directory, mounted the same way. See `docs/chap-cli.md`.

pub(crate) mod files;
mod model;
mod place;
pub(crate) mod plan;
mod pull;
mod start;

use crate::cli::{ChapArgs, ChapImage};
use crate::commands::Ctx;
use crate::docker;
use crate::error::{ChapError, Result};
use crate::interrupt::{self, Throwaway};
use crate::output;
use crate::project::Project;
use files::Snapshot;
use model::{Named, runs_in_docker, set_model_name};
use place::Place;
use plan::{ModelKind, RunSpec};
pub(crate) use pull::{pull_missing, pull_moving_tag, refuse_offline, size_note};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The exit code `docker run` gives when it could not start the container
/// at all: an image that does not pull, a mount docker refuses.
const DOCKER_RUN_FAILED: i32 = 125;

/// How many written files the closing line names.
const WRITTEN_LIMIT: usize = 8;

/// Run the chap CLI in a container, and say what it wrote.
pub fn run(ctx: &Ctx, args: &ChapArgs) -> Result<()> {
    if ctx.out.json {
        return Err(ChapError::Usage(
            "`chap-devops chap` prints chap's own output, so --json does not apply; drop it"
                .to_string(),
        )
        .into());
    }
    let cwd = std::env::current_dir()
        .map_err(|e| anyhow::anyhow!("reading the current directory: {e}"))?;
    let help = plan::is_help(&args.args);
    if let Some(why) = plan::needs_a_browser(&args.args) {
        return Err(ChapError::Usage(why).into());
    }
    let mut place = Place::find(ctx, args.group.as_deref())?;
    let mut chap_args = args.args.clone();
    // A run that only asks for help touches no model.
    let named = match help {
        true => Named::default(),
        false => Named::read(&chap_args, &cwd),
    };
    named.check(&cwd, &place)?;
    let kinds = named.kinds();
    let found = model::find(ctx, &named, &cwd, &place)?;

    // The tag first: both images have the same chap at a tag, and which of
    // them is already on this machine decides the image.
    let runs_models = named.id(&cwd).is_none() && kinds.iter().any(plan::needs_worker);
    let needs_worker = match args.image {
        Some(image) => image == ChapImage::Worker,
        None => runs_models,
    };
    let tag = resolve_tag(
        ctx,
        args.tag.as_deref(),
        place.deployment.as_ref(),
        needs_worker,
    )?;
    if let Some(why) = kinds
        .iter()
        .find_map(|kind| plan::too_old(&chap_args, kind, &tag))
    {
        return Err(ChapError::Usage(why).into());
    }
    let image = args.image.unwrap_or_else(|| {
        let core = format!("{}:{tag}", plan::CORE_REPOSITORY);
        let worker = format!("{}:{tag}", plan::WORKER_REPOSITORY);
        let here = docker::image_ids(&[core.clone(), worker.clone()]);
        plan::image_for(
            needs_worker,
            here.contains_key(&core),
            here.contains_key(&worker),
        )
    });
    let repository = plan::repository(image);
    let reference = format!("{repository}:{tag}");
    refuse_offline(ctx, &reference)?;

    if args.image == Some(ChapImage::Core) && runs_models {
        output::warn(
            "the core image has no R, so an R model fails in it with `Rscript: not found`; \
             without --image, chap-devops runs this model in the worker image",
        );
    }
    if !args.docker && !named.as_chapkit {
        for (name, kind) in named.names.iter().zip(&kinds) {
            if runs_in_docker(ctx, kind, &cwd) {
                return Err(ChapError::Usage(format!(
                    "`{name}` runs in docker (`docker_env` in its MLproject), and the container \
                     has no docker socket; run it again with `chap-devops chap --docker ...`"
                ))
                .into());
            }
        }
    }

    let data = crate::paths::data_dir().join("chap");
    for dir in ["runs", "cache"] {
        std::fs::create_dir_all(data.join(dir))
            .map_err(|e| anyhow::anyhow!("creating {}: {e}", data.join(dir).display()))?;
    }
    // chap does not make the directory of an output file, and fails with a
    // traceback when it is not there; chap-devops makes it.
    let outputs: Vec<PathBuf> = plan::output_files(&chap_args)
        .iter()
        .map(|file| plan::normalize(&cwd.join(file)))
        .collect();
    for file in &outputs {
        if let Some(dir) = file.parent()
            && !dir.exists()
        {
            std::fs::create_dir_all(dir)
                .map_err(|e| anyhow::anyhow!("creating {}: {e}", dir.display()))?;
        }
    }
    // A model in `chap.yaml` or in a list is not an argument of its own.
    // The list itself is no path: read as one, it would mount a directory
    // above the models.
    let lists = plan::values_of(&chap_args, &["--base-model-names"]);
    let paths: Vec<String> = chap_args
        .iter()
        .filter(|arg| {
            let value = arg.strip_prefix("--base-model-names=").unwrap_or(arg);
            !(value.contains(',') && lists.contains(&value))
        })
        .chain(&named.names)
        .cloned()
        .collect();
    let mounts =
        plan::mounts(&paths, &cwd, std::slice::from_ref(&data)).map_err(ChapError::Usage)?;

    pull_moving_tag(ctx, args.tag.as_deref(), &reference);
    announce(&Announce {
        args: &chap_args,
        image,
        reference: &reference,
        cwd: &cwd,
        mounts: &mounts,
        place: &place,
        socket: args.docker,
        list_models: found.is_none() && matches!(named.single(), ModelKind::Chapkit(_)),
    });
    // Before anything runs in the image: the check of the model does too.
    pull_missing(&reference)?;

    // A model id, or the URL of a model chap-devops knows: start the model when it
    // does not run, and give chap its URL on the network.
    let (model, mut guard) = match found {
        Some(found) => {
            let (model, guard) = start::start(ctx, args, found, &place)?;
            (Some(model), guard)
        }
        None => (None, None),
    };
    if place.network.is_none() && model.is_some() {
        place = Place::find(ctx, args.group.as_deref())?;
    }
    let service = match (&model, named.single()) {
        (Some(model), _) => Some(model.url()),
        (None, ModelKind::Chapkit(url)) => Some(url),
        _ => None,
    };

    // A chapkit service has to answer before chap is started, or chap ends
    // in a traceback. One that this run started is given the time to.
    if let Some(url) = &service {
        set_model_name(&mut chap_args, url);
        let network = place.network.as_deref();
        let wait = match &guard {
            Some(_) => Duration::from_secs(args.timeout),
            None => Duration::ZERO,
        };
        let answers = start::wait_for(&reference, network, url, wait);
        interrupt::check("chap was not started")?;
        if !answers {
            let message = match &model {
                Some(model) => format!(
                    "{} did not answer on {url} within {}s; `chap-devops -C {} logs {}` says why",
                    model.service,
                    args.timeout,
                    place
                        .project
                        .as_ref()
                        .map(|p| p.dir.display().to_string())
                        .unwrap_or_default(),
                    model.service
                ),
                None => plan::unreachable_message(url),
            };
            return Err(ChapError::Usage(message).into());
        }
        if let Some(guard) = &mut guard {
            guard.answered();
        }
        let name = model
            .as_ref()
            .map(|m| format!("{} at ", m.id))
            .unwrap_or_default();
        output::notice(&format!("model: {name}{url} answers"));
    }

    let socket_group = args.docker.then(|| {
        let gid = docker::socket_gid(crate::backup::BUSYBOX_IMAGE, ctx.registry.offline);
        if gid.is_none() {
            output::warn(
                "could not read the docker socket's group; the run may be refused the socket",
            );
        }
        gid
    });
    interrupt::install();
    let mut container = Throwaway::new("chap-devops-chap");
    let spec = RunSpec {
        image: reference.clone(),
        name: Some(container.name().to_string()),
        offline: ctx.registry.offline,
        cwd: cwd.clone(),
        mounts: mounts.clone(),
        data,
        user: host_user(),
        network: place.network.clone(),
        docker: socket_group,
        tty: std::io::stdin().is_terminal() && std::io::stdout().is_terminal(),
        program: "chap",
        args: chap_args,
    };

    let roots: Vec<PathBuf> = std::iter::once(cwd.clone()).chain(mounts).collect();
    let before = Snapshot::take(&roots, &outputs);
    let code = docker::run_stoppable(&plan::docker_args(&spec), container.name())?;
    if code != DOCKER_RUN_FAILED {
        container.finished();
    }
    drop(container);
    let written = before.written(&Snapshot::take(&roots, &outputs));

    let mut result = Ok(());
    ctx.out.report_stderr(|lines| {
        result = finish(code, help, &written, &cwd, &reference, lines);
        if let (Some(model), None, true) = (&model, &guard, args.stop) {
            lines.info(format!(
                "{} ran before this run, so --stop left it running",
                model.id
            ));
        }
    })?;
    // The guard goes last: it stops the model, or says that it keeps running.
    drop(guard);
    result
}

/// The run's own result: the closing line, or the error that names chap's
/// exit status.
fn finish(
    code: i32,
    help: bool,
    written: &[PathBuf],
    cwd: &Path,
    reference: &str,
    lines: &mut output::Report,
) -> Result<()> {
    match code {
        0 => {
            if !help {
                report(written, cwd, lines);
            }
            Ok(())
        }
        _ if interrupt::requested() => {
            let wrote = match written.is_empty() {
                true => String::new(),
                false => format!(
                    "; it wrote {}",
                    files::describe(written, cwd, WRITTEN_LIMIT)
                ),
            };
            Err(ChapError::Interrupted(format!("chap did not finish{wrote}")).into())
        }
        DOCKER_RUN_FAILED => Err(ChapError::Exited {
            command: "docker run",
            code,
            next: format!(
                "docker could not start {reference}, and its message is above; \
                 `chap-devops chap --tag TAG` picks another chap-core tag"
            ),
        }
        .into()),
        _ => {
            if !written.is_empty() {
                report(written, cwd, lines);
            }
            Err(ChapError::Exited {
                command: "chap",
                code,
                next: "its own message is above".to_string(),
            }
            .into())
        }
    }
}

/// The tag to run: `--tag`, else the deployment's own, else the newest
/// release. Without network, the newest local tag: of the worker image when
/// the run needs it, and else of either image, since both carry the same chap
/// at a tag.
pub(crate) fn resolve_tag(
    ctx: &Ctx,
    asked: Option<&str>,
    deployment: Option<&Project>,
    needs_worker: bool,
) -> Result<String> {
    if let Some(tag) = asked {
        return Ok(tag.to_string());
    }
    if let Some(project) = deployment {
        return Ok(project.state.chap_image_tag.clone());
    }
    let local = || {
        let mut tags = docker::local_tags(plan::WORKER_REPOSITORY);
        if !needs_worker {
            tags.extend(docker::local_tags(plan::CORE_REPOSITORY));
        }
        plan::newest_tag(&tags)
    };
    let core = plan::CORE_REPOSITORY;
    if ctx.registry.offline {
        return local().ok_or_else(|| {
            anyhow::anyhow!(
                "--offline needs a chap-core or chap-worker image on this machine, and there is \
                 none; run once without --offline, or `docker pull --platform {} {core}:TAG`",
                crate::compose::AMD64_PLATFORM
            )
        });
    }
    match crate::chapcore::latest_release(ctx.registry.timeout) {
        Ok(tag) => Ok(tag),
        Err(err) => {
            let tag = local().ok_or_else(|| {
                err.context(
                    "the newest chap-core release could not be read, and this machine has no \
                     chap-core or chap-worker image; pass `--tag TAG`",
                )
            })?;
            output::warn(&format!(
                "the newest chap-core release could not be read; using {tag}, the newest \
                 image on this machine"
            ));
            Ok(tag)
        }
    }
}

/// The user and group to run as, so the files chap writes belong to the
/// person who ran it.
#[cfg(unix)]
pub(crate) fn host_user() -> Option<(u32, u32)> {
    let id = |flag: &str| -> Option<u32> {
        let out = std::process::Command::new("id").arg(flag).output().ok()?;
        String::from_utf8_lossy(&out.stdout).trim().parse().ok()
    };
    Some((id("-u")?, id("-g")?))
}

#[cfg(not(unix))]
pub(crate) fn host_user() -> Option<(u32, u32)> {
    None
}

/// The lines before the run: the image, the directories chap sees, and the
/// models it can reach. A run that only asks for help gets the first line.
struct Announce<'a> {
    args: &'a [String],
    image: ChapImage,
    reference: &'a str,
    cwd: &'a Path,
    mounts: &'a [PathBuf],
    place: &'a Place,
    socket: bool,
    /// Whether to list the models on the network: for a URL chap-devops did not
    /// resolve to one of them.
    list_models: bool,
}

fn announce(what: &Announce) {
    let Announce {
        args,
        image,
        reference,
        cwd,
        mounts,
        place,
        socket,
        list_models,
    } = *what;
    let command = args.first().map(String::as_str).unwrap_or("--help");
    let pull = size_note(reference, image);
    output::notice(&format!("running `chap {command}` in {reference}{pull}"));
    if plan::is_help(args) {
        return;
    }
    let mut seen: Vec<String> = vec![cwd.display().to_string()];
    seen.extend(mounts.iter().map(|dir| dir.display().to_string()));
    output::notice(&format!(
        "files: chap reads and writes in {}",
        seen.join(", ")
    ));
    if place.deployment.as_ref().is_some_and(|p| p.dir == cwd) {
        output::notice(
            "files: this is the deployment directory; a subdirectory (`mkdir eval && cd eval`) \
             keeps chap's files apart from the compose files",
        );
    }
    let urls = place.model_urls();
    // A model chap-devops resolved gets its own line once it answers; the list is
    // for a URL that may be one of them.
    if list_models && place.network.is_some() && !urls.is_empty() {
        output::notice(&format!("models: {}", urls.join(", ")));
    }
    if socket {
        output::warn("--docker gives the container control of docker on this machine");
    }
}

/// The closing lines: what the run wrote, and what to do with it.
fn report(written: &[PathBuf], cwd: &Path, lines: &mut output::Report) {
    if written.is_empty() {
        lines.info(format!(
            "chap finished; it wrote no file in {}",
            cwd.display()
        ));
        return;
    }
    lines.info(format!(
        "chap finished; it wrote {}",
        files::describe(written, cwd, WRITTEN_LIMIT)
    ));
    let evaluation = written
        .iter()
        .find(|path| path.extension().is_some_and(|ext| ext == "nc"));
    if let Some(nc) = evaluation {
        let name = nc.strip_prefix(cwd).unwrap_or(nc).to_string_lossy();
        let html = Path::new(name.as_ref()).with_extension("html");
        lines.hint(format!(
            "`chap-devops chap plot-backtest {name} --output-file {}` plots it",
            html.display()
        ));
    }
}

#[cfg(test)]
mod tests;
