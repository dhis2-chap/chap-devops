//! The tree that comes from docker's answers, and the fixtures of the screen
//! tests in `tests/`.

mod app;
mod view;

use super::app::App;
use super::data::{Deployment, Kind, Node, build};
use crate::docker::{Labeled, Usage};
use crate::project::{EnabledModel, Project, ProjectState};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn container(project: &str, service: &str, role: &str, state: &str, status: &str) -> Labeled {
    let mut labels = BTreeMap::from([
        (
            "com.docker.compose.project".to_string(),
            project.to_string(),
        ),
        (
            "com.docker.compose.service".to_string(),
            service.to_string(),
        ),
        (
            "com.docker.compose.project.working_dir".to_string(),
            format!("/deploy/{project}"),
        ),
        (
            "io.github.dhis2-chap.chap-devops.role".to_string(),
            role.to_string(),
        ),
    ]);
    if role == "model" {
        labels.insert(
            "io.github.dhis2-chap.chap-devops.model".to_string(),
            service.replace('-', "_"),
        );
    }
    Labeled {
        id: format!("id-{service}"),
        name: format!("{project}-{service}-1"),
        state: state.to_string(),
        status: status.to_string(),
        labels,
    }
}

fn model(service: &str, port: Option<u16>) -> EnabledModel {
    EnabledModel {
        previous: None,
        reads_port: false,
        service_id: service.to_string(),
        image: format!("ghcr.io/chap-models/{service}"),
        image_tag: "sha-1".to_string(),
        image_digest: None,
        version: "1.0.0".to_string(),
        channel: None,
        host_port: port,
        bind: None,
        data_dir: "/app/data".to_string(),
        data_dir_given: false,
        user: "1000:1000".to_string(),
        user_from: Default::default(),
        platform: None,
        multi_arch: false,
        compose_file: format!("compose.{service}.yml"),
    }
}

/// A reader that knows one deployment, `demo`, with chap-core and two models.
fn loader(dir: &Path) -> Option<Deployment> {
    (dir == Path::new("/deploy/demo")).then(|| {
        let mut state = ProjectState {
            compose_project: "demo".to_string(),
            api_port: 8700,
            ..ProjectState::default()
        };
        state.models.insert(
            "chapkit_ewars_model".to_string(),
            model("chapkit-ewars-model", Some(5001)),
        );
        state.models.insert(
            "auto_arima_chapkit".to_string(),
            model("auto-arima-chapkit", None),
        );
        Deployment {
            project: Project {
                dir: PathBuf::from("/deploy/demo"),
                state,
            },
            services: vec![("chap".to_string(), "chap-core")],
        }
    })
}

/// The tree of `containers`, with no numbers.
fn tree(containers: &[Labeled]) -> Vec<Node> {
    build(containers, &BTreeMap::new(), &[], &loader)
}

/// A screen that shows `containers`.
fn app_with(containers: &[Labeled]) -> App {
    let mut app = App {
        interval: 2,
        ..App::default()
    };
    app.looked(Ok(tree(containers)), "12:00:00".to_string());
    app
}

/// `demo` with chap-core and a model, both up.
fn demo() -> [Labeled; 2] {
    [
        container("demo", "chap", "chap-core", "running", "Up (healthy)"),
        container("demo", "chapkit-ewars-model", "model", "running", "Up"),
    ]
}

#[test]
fn containers_group_into_deployments_with_chap_core_first_and_urls_filled_in() {
    let containers = [
        container(
            "demo",
            "chapkit-ewars-model",
            "model",
            "running",
            "Up 1 minute",
        ),
        container(
            "demo",
            "chap",
            "chap-core",
            "running",
            "Up 2 minutes (healthy)",
        ),
        container(
            "demo",
            "chapkit-ewars-model-init",
            "model",
            "exited",
            "Exited (0)",
        ),
        container(
            "other",
            "dhis2",
            "dhis2",
            "exited",
            "Exited (1) 1 minute ago",
        ),
    ];
    let usage = BTreeMap::from([(
        "demo-chap-1".to_string(),
        Usage {
            cpu: "3.10%".to_string(),
            memory: "300MiB / 8GiB".to_string(),
        },
    )]);
    let nodes = build(&containers, &usage, &[], &loader);

    assert_eq!(nodes.len(), 2);
    let demo = &nodes[0];
    assert_eq!(demo.name, "demo");
    assert_eq!(demo.kind, Kind::Init);
    let services: Vec<&str> = demo.services.iter().map(|s| s.service.as_str()).collect();
    // The finished init container is left out, and the model with no
    // container is not.
    assert_eq!(
        services,
        ["chap", "auto-arima-chapkit", "chapkit-ewars-model"]
    );
    assert_eq!(demo.services[0].health.as_deref(), Some("healthy"));
    assert_eq!(demo.services[0].cpu.as_deref(), Some("3.10%"));
    assert_eq!(
        demo.services[0].url.as_deref(),
        Some("http://localhost:8700")
    );
    assert_eq!(
        demo.services[2].url.as_deref(),
        Some("http://localhost:5001")
    );
    assert_eq!(demo.running(), 2);
    // A deployment whose directory cannot be read still shows.
    assert_eq!(nodes[1].name, "other");
    assert_eq!(nodes[1].services[0].url, None);
}

/// A deployment that was never started shows everything `up` would start.
#[test]
fn a_known_deployment_lists_its_services_that_have_no_container() {
    let nodes = build(
        &[],
        &BTreeMap::new(),
        &[PathBuf::from("/deploy/demo")],
        &loader,
    );
    assert_eq!(nodes.len(), 1);
    let states: Vec<(&str, &str)> = nodes[0]
        .services
        .iter()
        .map(|s| (s.service.as_str(), s.state.as_str()))
        .collect();
    assert_eq!(
        states,
        [
            ("chap", "not created"),
            ("auto-arima-chapkit", "not created"),
            ("chapkit-ewars-model", "not created")
        ]
    );
    assert_eq!(nodes[0].count(), "0/3 running");
    // No host port, but chap-core's proxy reaches it.
    assert!(
        nodes[0].services[1]
            .url
            .as_deref()
            .unwrap()
            .contains("/v2/services/auto-arima-chapkit/run/"),
        "{:?}",
        nodes[0].services[1].url
    );
}

/// The services come from the compose files of the directory, and a one-shot
/// is not one of them: it is not there to stay up.
#[test]
fn a_deployment_reads_its_services_from_its_compose_files() {
    let temp = tempfile::tempdir().expect("a directory");
    let project = Project {
        dir: temp.path().to_path_buf(),
        state: ProjectState {
            compose_project: "demo".to_string(),
            compose_files: vec!["compose.yml".to_string(), "compose.dhis2.yml".to_string()],
            ..ProjectState::default()
        },
    };
    project.save().expect("the state is written");
    let write = |file: &str, text: &str| {
        std::fs::write(temp.path().join(file), text).expect("a compose file");
    };
    write("compose.yml", "services:\n  chap: {}\n  redis: {}\n");
    write(
        "compose.dhis2.yml",
        "services:\n  dhis2: {}\n  dhis2-db: {}\n  dhis2-dump: {}\n  dhis2-prep: {}\n",
    );
    // Not in the `-f` list, so not in the deployment.
    write("compose.ogs.yml", "services:\n  ogs: {}\n");

    let read = super::data::read(temp.path()).expect("a deployment");
    let services: Vec<(&str, &str)> = read
        .services
        .iter()
        .map(|(name, role)| (name.as_str(), *role))
        .collect();
    assert_eq!(
        services,
        [
            ("chap", "chap-core"),
            ("redis", "chap-core"),
            ("dhis2", "dhis2"),
            ("dhis2-db", "dhis2")
        ]
    );
}

/// An init container that failed is why its model does not start, so it shows;
/// the one that did its task does not.
#[test]
fn an_init_container_that_failed_shows_with_its_exit_code() {
    let init = |status: &str| {
        tree(&[container(
            "demo",
            "chapkit-ewars-model-init",
            "model",
            "exited",
            status,
        )])
    };
    let failed = init("Exited (1) 2 minutes ago");
    let row = failed[0]
        .services
        .iter()
        .find(|s| s.service == "chapkit-ewars-model-init")
        .expect("the init container");
    assert_eq!(row.state_text(), "exited (1)");
    assert_eq!(failed[0].count(), "0/4 running");

    assert!(init("Exited (0) 2 minutes ago").is_empty());
}

/// A one-shot that ended well is done: not a service that is down.
#[test]
fn a_one_shot_that_ended_well_is_done_and_not_in_the_count() {
    let nodes = tree(&[
        container("other", "dhis2", "dhis2", "running", "Up 1 minute"),
        container(
            "other",
            "dhis2-db",
            "dhis2",
            "exited",
            "Exited (0) 1 minute ago",
        ),
        container(
            "other",
            "dhis2-dump",
            "dhis2",
            "exited",
            "Exited (0) 1 minute ago",
        ),
        container(
            "other",
            "dhis2-prep",
            "dhis2",
            "exited",
            "Exited (3) 1 minute ago",
        ),
        container(
            "other",
            "ogs",
            "ogs",
            "restarting",
            "Restarting (137) 1 second ago",
        ),
    ]);
    let states: Vec<String> = nodes[0].services.iter().map(|s| s.state_text()).collect();
    assert_eq!(
        states,
        [
            "running",
            "exited (0)",
            "done",
            "exited (3)",
            "restarting (137)"
        ]
    );
    assert_eq!(nodes[0].count(), "1/4 running");
}

#[test]
fn a_log_line_holds_only_what_a_cell_can_show() {
    assert_eq!(
        super::printable("\tat Foo\u{7}.bar()\r"),
        "    at Foo.bar()"
    );
}
