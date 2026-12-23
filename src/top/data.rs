//! What `chap-devops top` shows: every chap-devops deployment on the machine as a node,
//! with its services under it.

use crate::components::{DHIS2_COMPOSE, OGS_COMPOSE, S3_COMPOSE};
use crate::compose::is_one_shot;
use crate::compose::render::labels::{ROLE_CHAP_CORE, ROLE_DHIS2, ROLE_MODEL, ROLE_OGS, ROLE_S3};
use crate::docker::{self, Labeled};
use crate::project::{BASE_COMPOSE, Project};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The state of a service of the deployment that has no container.
pub const NOT_CREATED: &str = "not created";

/// How a deployment came to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// `chap-devops init`: a directory of the operator's own.
    Init,
    /// `chap-devops run`: a group chap-devops keeps under its data directory.
    Run,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Init => "init",
            Kind::Run => "run",
        }
    }
}

/// One deployment.
#[derive(Debug, Clone, Serialize)]
pub struct Node {
    /// The compose project name.
    pub project: String,
    /// What a person calls it: the directory name, or `run/<group>`.
    pub name: String,
    pub kind: Kind,
    pub group: Option<String>,
    pub dir: Option<PathBuf>,
    pub services: Vec<Service>,
}

impl Node {
    pub fn running(&self) -> usize {
        self.services
            .iter()
            .filter(|s| s.state == "running")
            .count()
    }

    /// How many services there are to run: a one-shot that did its task has
    /// nothing left to run.
    pub fn expected(&self) -> usize {
        self.services.iter().filter(|s| !s.is_done()).count()
    }

    /// `6/9 running`.
    pub fn count(&self) -> String {
        format!("{}/{} running", self.running(), self.expected())
    }
}

/// One compose service of a deployment.
#[derive(Debug, Clone, Serialize)]
pub struct Service {
    pub service: String,
    /// `chap-core`, `model`, `ogs`, `s3` or `dhis2`.
    pub role: String,
    /// The marketplace id, for a model.
    pub model: Option<String>,
    /// docker's state: `running`, `exited`, ...; [`NOT_CREATED`] when there
    /// is no container at all.
    pub state: String,
    /// The code the container ended with, when it ended.
    pub exit_code: Option<i32>,
    pub health: Option<String>,
    pub cpu: Option<String>,
    pub memory: Option<String>,
    pub url: Option<String>,
}

impl Service {
    /// Whether this is a one-shot that did its task: it is not running, and
    /// nothing is wrong.
    pub fn is_done(&self) -> bool {
        self.state == "exited" && self.exit_code == Some(0) && is_one_shot(&self.service)
    }

    /// The state in words: docker's own, with the health or the exit code.
    pub fn state_text(&self) -> String {
        if self.is_done() {
            return "done".to_string();
        }
        match (&self.health, self.exit_code) {
            (Some(health), _) => format!("{} ({health})", self.state),
            (None, Some(code)) => format!("{} ({code})", self.state),
            (None, None) => self.state.clone(),
        }
    }
}

/// A deployment as its directory describes it.
pub struct Deployment {
    pub project: Project,
    /// The services of chap-core and the components that stay up, each with
    /// its role. The models are in the state of the project.
    pub services: Vec<(String, &'static str)>,
}

/// Read the deployment in `dir`, or `None` when there is none to read.
pub fn read(dir: &Path) -> Option<Deployment> {
    let project = Project::load(dir).ok()?;
    let services = [
        (BASE_COMPOSE, ROLE_CHAP_CORE),
        (DHIS2_COMPOSE, ROLE_DHIS2),
        (OGS_COMPOSE, ROLE_OGS),
        (S3_COMPOSE, ROLE_S3),
    ]
    .into_iter()
    .filter(|(file, _)| project.state.compose_files.iter().any(|f| f == file))
    .filter_map(|(file, role)| {
        let text = std::fs::read_to_string(project.dir.join(file)).ok()?;
        Some((crate::compose::spec::compose_services(&text)?, role))
    })
    .flat_map(|(names, role)| names.into_iter().map(move |name| (name, role)))
    .filter(|(name, _)| !is_one_shot(name))
    .collect();
    Some(Deployment { project, services })
}

/// Every deployment there is to show, from the containers docker knows and
/// from the deployments on disk that have none, or why docker did not answer.
///
/// `known` are deployment directories to show even without containers: the
/// one the command was run in, and every `chap-devops run` group.
pub fn collect(known: &[PathBuf]) -> Result<Vec<Node>, String> {
    let containers = docker::chap_devops_containers()?;
    Ok(build(&containers, &usage(&containers), known, &read))
}

/// What the containers use, by container name; docker is not asked when none
/// of them runs.
pub fn usage(containers: &[Labeled]) -> BTreeMap<String, docker::Usage> {
    match containers.iter().any(|c| c.state == "running") {
        true => docker::container_usage(),
        false => BTreeMap::new(),
    }
}

/// [`collect`] with docker's answers and the reader of a directory handed in.
pub fn build(
    containers: &[Labeled],
    usage: &BTreeMap<String, docker::Usage>,
    known: &[PathBuf],
    read: &dyn Fn(&Path) -> Option<Deployment>,
) -> Vec<Node> {
    let mut nodes: BTreeMap<String, Node> = BTreeMap::new();
    let mut deployments: BTreeMap<String, Deployment> = BTreeMap::new();

    for container in containers {
        let Some(project_name) = container.label(docker::COMPOSE_PROJECT_LABEL) else {
            continue;
        };
        let service = container
            .label(docker::COMPOSE_SERVICE_LABEL)
            .unwrap_or(&container.name)
            .to_string();
        let dir = container
            .label(docker::COMPOSE_DIR_LABEL)
            .map(PathBuf::from);
        if let Some(dir) = &dir
            && !deployments.contains_key(project_name)
            && let Some(deployment) = read(dir)
        {
            deployments.insert(project_name.to_string(), deployment);
        }
        let used = usage.get(&container.name);
        let service = Service {
            service,
            role: container
                .label(docker::ROLE_LABEL)
                .unwrap_or_default()
                .to_string(),
            model: container.label(docker::MODEL_LABEL).map(str::to_string),
            state: container.state.clone(),
            exit_code: container.exit_code(),
            health: container.health().map(str::to_string),
            cpu: used.map(|u| u.cpu.clone()).filter(|c| !c.is_empty()),
            memory: used.map(|u| u.memory.clone()).filter(|m| !m.is_empty()),
            url: None,
        };
        // An init container that did its task is not something to watch; one
        // that failed is the reason that its service does not start.
        if service.service.ends_with("-init") && service.is_done() {
            continue;
        }
        nodes
            .entry(project_name.to_string())
            .or_insert_with(|| {
                let group = container.label(docker::GROUP_LABEL).map(str::to_string);
                let kind = match container.label(docker::KIND_LABEL) {
                    Some("run") => Kind::Run,
                    _ => Kind::Init,
                };
                Node {
                    project: project_name.to_string(),
                    name: display_name(kind, group.as_deref(), dir.as_deref(), project_name),
                    kind,
                    group,
                    dir: dir.clone(),
                    services: Vec::new(),
                }
            })
            .services
            .push(service);
    }

    // The deployments asked about by path: shown even with no container.
    for dir in known {
        let Some(deployment) = read(dir) else {
            continue;
        };
        let project = &deployment.project;
        let Some(name) = project.compose_project_name() else {
            continue;
        };
        let group = project.state.group.clone();
        // A group with nothing in it is nothing to watch; `chap-devops run` makes
        // it again when it is wanted.
        if group.is_some() && project.state.models.is_empty() && !nodes.contains_key(&name) {
            continue;
        }
        nodes.entry(name.clone()).or_insert_with(|| {
            let kind = match group {
                Some(_) => Kind::Run,
                None => Kind::Init,
            };
            Node {
                project: name.clone(),
                name: display_name(kind, group.as_deref(), Some(dir), &name),
                kind,
                group,
                dir: Some(dir.clone()),
                services: Vec::new(),
            }
        });
        deployments.entry(name).or_insert(deployment);
    }

    let mut out: Vec<Node> = nodes.into_values().collect();
    for node in &mut out {
        if let Some(deployment) = deployments.get(&node.project) {
            add_not_created(node, deployment);
            let project = &deployment.project;
            for service in &mut node.services {
                service.url = url_of(project, service);
                if service.model.is_none() {
                    service.model = project
                        .state
                        .models
                        .iter()
                        .find(|(_, m)| m.service_id == service.service)
                        .map(|(id, _)| id.clone());
                }
            }
        }
        node.services
            .sort_by_key(|s| (role_order(&s.role), s.service.clone()));
    }
    out.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    out
}

/// Add the services of the deployment that have no container.
fn add_not_created(node: &mut Node, deployment: &Deployment) {
    let models = deployment
        .project
        .state
        .models
        .iter()
        .map(|(id, model)| (&model.service_id, ROLE_MODEL, Some(id.clone())));
    let defined = deployment
        .services
        .iter()
        .map(|(name, role)| (name, *role, None))
        .chain(models);
    for (name, role, model) in defined {
        if node.services.iter().any(|s| s.service == *name) {
            continue;
        }
        node.services.push(Service {
            service: name.clone(),
            role: role.to_string(),
            model,
            state: NOT_CREATED.to_string(),
            exit_code: None,
            health: None,
            cpu: None,
            memory: None,
            url: None,
        });
    }
}

/// What a person calls a deployment.
fn display_name(kind: Kind, group: Option<&str>, dir: Option<&Path>, project: &str) -> String {
    match (kind, group) {
        (Kind::Run, Some(group)) => format!("run/{group}"),
        _ => dir
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| project.to_string()),
    }
}

/// chap-core first, then the components, then the models.
fn role_order(role: &str) -> u8 {
    match role {
        "chap-core" => 0,
        "dhis2" => 1,
        "ogs" => 2,
        "s3" => 3,
        "model" => 4,
        _ => 5,
    }
}

/// Where a service answers from this machine, when it has a web address.
fn url_of(project: &Project, service: &Service) -> Option<String> {
    use crate::components::Component;
    use crate::open::{Openable, resolve};
    if let Some((id, model)) = project
        .state
        .models
        .iter()
        .find(|(_, m)| m.service_id == service.service)
    {
        return crate::commands::enable::ModelRef::of(id, model, project).url;
    }
    let component = match service.service.as_str() {
        // The API's own address, which is what every client is pointed at,
        // rather than the documentation page `chap-devops open` lands on.
        crate::compose::API_SERVICE if project.state.components.chap_core.enabled => {
            return Some(project.api_url());
        }
        crate::compose::OGS_SERVICE => Component::Ogs,
        crate::compose::DHIS2_SERVICE => Component::Dhis2,
        _ => return None,
    };
    match resolve(component, &project.state.components, &project.api_url()) {
        Openable::Url { url, .. } => Some(url),
        _ => None,
    }
}
