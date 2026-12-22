//! The models a `chap-devops chap` run names, on its command line or in the
//! `chap.yaml` of a Chap project, and what each one asks of the run.

use super::place::{Place, loopback_refusal};
use super::plan::{self, ModelKind};
use super::start::{self, Model};
use crate::commands::Ctx;
use crate::error::{ChapError, Result};
use std::path::Path;
use yaml_serde::Value;

/// The file that gives chap its defaults in a Chap project, from chap-core
/// v2.7.0. chap reads only the one in the current directory.
const PROJECT_FILE: &str = "chap.yaml";

/// The chap commands that read [`PROJECT_FILE`]. Each one has a section of
/// that name in it, which goes before the keys at the top.
const PROJECT_COMMANDS: &[&[&str]] = &[
    &["eval"],
    &["validate"],
    &["model", "schema"],
    &["sanity-check-model"],
];

/// Where the names of the models come from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Source {
    #[default]
    ModelName,
    /// `--base-model-names` of `chap evaluate-ensemble`, a list.
    BaseModelNames,
    ProjectFile,
}

/// The models of a run.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Named {
    pub(super) names: Vec<String>,
    pub(super) source: Source,
    /// Whether chap starts the MLproject as a chapkit service.
    pub(super) as_chapkit: bool,
}

impl Named {
    /// Read the models from the chap arguments, and else from `chap.yaml`.
    pub(super) fn read(args: &[String], cwd: &Path) -> Named {
        let as_chapkit = plan::as_chapkit(args);
        if let Some(name) = plan::values_of(args, &["--model-name"]).first() {
            return Named {
                names: vec![name.to_string()],
                source: Source::ModelName,
                as_chapkit,
            };
        }
        let lists = plan::values_of(args, &["--base-model-names"]);
        if !lists.is_empty() {
            return Named {
                names: lists
                    .iter()
                    .flat_map(|list| list.split(','))
                    .map(|name| name.trim().to_string())
                    .filter(|name| !name.is_empty())
                    .collect(),
                source: Source::BaseModelNames,
                as_chapkit,
            };
        }
        let project = std::fs::read_to_string(cwd.join(PROJECT_FILE)).unwrap_or_default();
        let from_project = named_in_project(args, &project);
        Named {
            as_chapkit: as_chapkit || from_project.as_chapkit,
            ..from_project
        }
    }

    /// What each model is: one [`ModelKind::None`] for a run with no model.
    pub(super) fn kinds(&self) -> Vec<ModelKind> {
        match self.names.is_empty() {
            true => vec![ModelKind::None],
            false => self
                .names
                .iter()
                .map(|name| plan::model_kind(Some(name)))
                .collect(),
        }
    }

    /// The one model that chap-devops starts or asks for an answer. The base
    /// models of an ensemble are directories and repositories.
    pub(super) fn single(&self) -> ModelKind {
        match self.source {
            Source::BaseModelNames => ModelKind::None,
            _ => plan::model_kind(self.names.first().map(String::as_str)),
        }
    }

    /// The model id that `--model-name` gives, when it is one. chap itself
    /// takes no id, so one in `chap.yaml` is not read as such.
    pub(super) fn id(&self, cwd: &Path) -> Option<String> {
        if self.source != Source::ModelName {
            return None;
        }
        let kind = self.single();
        let exists = matches!(&kind, ModelKind::Local(path) if cwd.join(path).exists());
        plan::id_candidate(&kind, exists)
    }

    /// Refuse a model that cannot work in the container.
    pub(super) fn check(&self, cwd: &Path, place: &Place) -> Result<()> {
        for (name, kind) in self.names.iter().zip(self.kinds()) {
            let why = match kind {
                ModelKind::Chapkit(url) => {
                    plan::loopback_port(&url).map(|port| match self.source {
                        Source::BaseModelNames => plan::loopback_refusal(
                            &url,
                            "--base-model-names",
                            &plan::host_url(port),
                        ),
                        _ => loopback_refusal(&url, port, place),
                    })
                }
                ModelKind::Image(image) => Some(format!(
                    "chap cannot start `docker://{image}` in the container, which has no docker \
                     command; give a model id such as `--model-name auto_arima_chapkit`, or the \
                     `http://` URL of a model service that runs"
                )),
                ModelKind::Local(path) if !cwd.join(&path).exists() && self.id(cwd).is_none() => {
                    Some(self.no_directory(name))
                }
                _ => None,
            };
            if let Some(why) = why {
                return Err(ChapError::Usage(why).into());
            }
        }
        Ok(())
    }

    fn no_directory(&self, name: &str) -> String {
        match self.source {
            Source::ModelName => format!(
                "`{name}` is not a directory here; give a model directory, a GitHub URL or a \
                 model id such as `auto_arima_chapkit`"
            ),
            Source::BaseModelNames => format!(
                "`{name}` is not a directory here; give a model directory or a GitHub URL in \
                 `--base-model-names`"
            ),
            Source::ProjectFile => format!(
                "`{name}`, the `model_name` in `{PROJECT_FILE}`, is not a directory here; correct \
                 it, or give a model with `--model-name`"
            ),
        }
    }
}

/// The model that `chap.yaml`, with the text `project`, gives the chap command
/// in `args`: nothing for a command that does not read the file.
pub(super) fn named_in_project(args: &[String], project: &str) -> Named {
    let command = PROJECT_COMMANDS
        .iter()
        .find(|command| args.iter().take(command.len()).eq(command.iter()));
    let file = yaml_serde::from_str::<Value>(project).ok();
    let (Some(command), Some(file)) = (command, file) else {
        return Named::default();
    };
    let section = command.iter().fold(&file, |value, key| &value[*key]);
    let places = [section, &file];
    let name = places.iter().find_map(|value| value["model_name"].as_str());
    let as_chapkit = places
        .iter()
        .find_map(|value| value["run_config"]["as_chapkit"].as_bool());
    Named {
        names: name.map(str::to_string).into_iter().collect(),
        source: Source::ProjectFile,
        as_chapkit: as_chapkit.unwrap_or(false),
    }
}

/// A chapkit model that chap-devops finds for the run.
pub(super) enum Found {
    /// A model of the deployment or group.
    Known(Model),
    /// A marketplace id outside a deployment, to start in a `chap-devops run`
    /// group.
    Marketplace(String),
}

/// The model of the run, when it is a model id or the URL of a model
/// chap-devops knows. `None` for the rest: the probe before the run says
/// whether another URL answers.
///
/// A marketplace id in a deployment that does not have it is refused, because
/// a new model changes the deployment, and that is `chap-devops models enable`.
pub(super) fn find(ctx: &Ctx, named: &Named, cwd: &Path, place: &Place) -> Result<Option<Found>> {
    let id = named.id(cwd);
    let host = match named.single() {
        ModelKind::Chapkit(url) => plan::url_host(&url),
        _ => None,
    };
    if id.is_none() && host.is_none() {
        return Ok(None);
    }
    let known = place
        .project
        .as_ref()
        .and_then(|project| start::model_in(project, id.as_deref(), host.as_deref()));
    if let Some(model) = known {
        return Ok(Some(Found::Known(model)));
    }
    let Some(id) = id else {
        return Ok(None);
    };
    let registry = crate::commands::registry_for(ctx, place.deployment.as_ref())?;
    if registry.get(&id).is_none() {
        return Err(ChapError::Usage(format!(
            "`{id}` is not a directory here and not a marketplace model id; give a model \
             directory, a GitHub URL, or an id from `chap-devops models search {id}`"
        ))
        .into());
    }
    if let Some(project) = &place.deployment {
        return Err(ChapError::Usage(format!(
            "`{id}` is not a model of the deployment at {}; `chap-devops models enable {id}` adds \
             it, and `chap-devops models list` lists the ids",
            project.dir.display()
        ))
        .into());
    }
    Ok(Some(Found::Marketplace(id)))
}

/// Whether the model's `MLproject` asks for `docker_env`. `false` when it
/// cannot be read: chap-core says so itself if it does, so this check only
/// moves the answer before the run.
pub(super) fn runs_in_docker(ctx: &Ctx, kind: &ModelKind, cwd: &Path) -> bool {
    let text = match kind {
        ModelKind::Local(dir) => std::fs::read_to_string(cwd.join(dir).join("MLproject")).ok(),
        ModelKind::GitHub {
            owner,
            repo,
            git_ref,
        } if !ctx.registry.offline => {
            let url = format!(
                "{}/{owner}/{repo}/{}/MLproject",
                crate::chapcore::raw_base(),
                git_ref.as_deref().unwrap_or("HEAD")
            );
            crate::chapcore::get_raw(&url, ctx.registry.timeout).ok()
        }
        _ => None,
    };
    text.is_some_and(|text| plan::uses_docker_env(&text))
}

/// Put `url` in place of the `--model-name` value, in either spelling.
pub(super) fn set_model_name(args: &mut [String], url: &str) {
    let mut next_is_value = false;
    for arg in args.iter_mut() {
        if next_is_value {
            *arg = url.to_string();
            return;
        }
        if arg == "--model-name" {
            next_is_value = true;
        } else if arg.starts_with("--model-name=") {
            *arg = format!("--model-name={url}");
            return;
        }
    }
}
