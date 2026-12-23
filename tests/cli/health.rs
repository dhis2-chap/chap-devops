//! `chap-devops status` and the `health` line of `chap-devops doctor` give the
//! same answer about containers that fail. A stand-in `docker` reports them.

use crate::common::*;
use serde_json::Value as Json;
use std::path::Path;

/// What `status` prints on both streams, for a run that has to fail.
fn status(sandbox: &Sandbox, bin: &Path) -> String {
    let out = chap_with_docker(sandbox, &sandbox.project(), bin, &["status"])
        .assert()
        .failure()
        .get_output()
        .clone();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// The `status --json` document.
fn status_json(sandbox: &Sandbox, bin: &Path) -> Json {
    json_of(&mut chap_with_docker(
        sandbox,
        &sandbox.project(),
        bin,
        &["--json", "status"],
    ))
}

/// The `health` check of `doctor`.
fn health(sandbox: &Sandbox, bin: &Path) -> Json {
    let report = json_of(&mut chap_with_docker(
        sandbox,
        &sandbox.project(),
        bin,
        &["--json", "doctor"],
    ));
    doctor_check(&report, "health").clone()
}

fn text(value: &Json) -> &str {
    value.as_str().unwrap_or_default()
}

/// A crash loop is not a deployment that nobody started.
#[test]
fn a_crash_loop_names_the_log_and_not_up() {
    let sandbox = Sandbox::new();
    let port = free_port().to_string();
    sandbox
        .init(&["--only", "ogs", "--ogs-port", &port])
        .assert()
        .success();
    let (_temp, bin) = docker_with_logs(
        &[r#"{"Service":"ogs","State":"restarting","Status":"Restarting (1) 5 seconds ago"}"#],
        &[("ogs", "ERROR: geoservice.yaml is not valid")],
    );

    let shown = status(&sandbox, &bin);
    assert!(
        shown.contains("1 of 1 component is unhealthy; `chap-devops logs ogs` says why"),
        "{shown}"
    );
    assert!(shown.contains("geoservice.yaml is not valid"), "{shown}");
    assert!(!shown.contains("start it with"), "{shown}");

    let check = health(&sandbox, &bin);
    assert_eq!(check["status"], "warn", "{check}");
    assert!(
        text(&check["detail"]).contains("not up: ogs (unhealthy)"),
        "{check}"
    );
}

/// A DHIS2 that waits for a database that failed does not start, and the
/// reason is in the log of the database.
#[test]
fn a_failed_dhis2_database_is_named_and_not_called_starting() {
    let sandbox = Sandbox::new();
    let port = free_port().to_string();
    sandbox
        .init(&["--only", "dhis2", "--dhis2-port", &port])
        .assert()
        .success();
    let (_temp, bin) = docker_with_logs(
        &[
            r#"{"Service":"dhis2-db","State":"running","Health":"unhealthy","Status":"Up 9 minutes"}"#,
            r#"{"Service":"dhis2","State":"created","Status":"Created"}"#,
        ],
        &[("dhis2-db", "FATAL: could not open file, the disk failed")],
    );

    let shown = status(&sandbox, &bin);
    assert!(
        shown.contains("1 of 1 component is unhealthy; `chap-devops logs dhis2-db` says why"),
        "{shown}"
    );
    assert!(shown.contains("why dhis2-db is unhealthy:"), "{shown}");
    assert!(!shown.contains("starting"), "{shown}");
    let report = status_json(&sandbox, &bin);
    assert_eq!(report["unhealthy"][0]["service"], "dhis2-db", "{report}");
    assert_eq!(health(&sandbox, &bin)["status"], "warn");
}

/// A chap-core that started moments ago is a start and not a failure, and
/// `--json` carries the error line.
#[test]
fn a_chap_core_that_starts_is_waited_for() {
    let sandbox = Sandbox::new();
    let port = free_port().to_string();
    sandbox
        .init(&["--models", "none", "--api-port", &port])
        .assert()
        .success();
    let (_temp, bin) = docker_with_ps_rows(&[
        r#"{"Service":"chap","State":"running","Health":"starting","Status":"Up 5 seconds"}"#,
    ]);

    let shown = status(&sandbox, &bin);
    assert!(shown.contains("is still starting"), "{shown}");
    let report = status_json(&sandbox, &bin);
    let message = &report["messages"][0];
    assert_eq!(message["level"], "warning", "{report}");
    assert!(
        text(&message["text"]).contains("run `chap-devops status` again in a moment"),
        "{report}"
    );
    let check = health(&sandbox, &bin);
    assert_eq!(check["status"], "warn", "{check}");
    assert!(text(&check["detail"]).ends_with("is starting"), "{check}");
}

/// A chap-core elsewhere is not started from here, so no line says to run
/// `up`, and doctor asks it although nothing runs here.
#[test]
fn a_chap_core_elsewhere_that_is_down_is_not_started_with_up() {
    let sandbox = Sandbox::new();
    let url = format!("http://127.0.0.1:{}", free_port());
    sandbox
        .init(&["--models", "none", "--chap-core-url", &url])
        .assert()
        .success();
    let (_temp, bin) = docker_with_ps_rows(&[]);

    let shown = status(&sandbox, &bin);
    assert!(shown.contains("start it there"), "{shown}");
    assert!(!shown.contains("Chap is not running"), "{shown}");
    let report = status_json(&sandbox, &bin);
    assert!(
        text(&report["messages"][0]["text"]).contains("start it there"),
        "{report}"
    );
    let check = health(&sandbox, &bin);
    assert_eq!(check["status"], "fail", "{check}");
    assert!(text(&check["fix"]).contains("start it there"), "{check}");
}

/// A deployment with nothing in it has nothing to start.
#[test]
fn doctor_starts_nothing_in_an_empty_deployment() {
    let sandbox = Sandbox::new();
    sandbox
        .init(&["--only", "none", "--models", "none"])
        .assert()
        .success();
    let (_temp, bin) = docker_with_ps_rows(&[]);
    let check = health(&sandbox, &bin);
    assert_eq!(check["status"], "skip", "{check}");
    assert!(
        text(&check["detail"]).starts_with("this deployment has no components and no models"),
        "{check}"
    );
    assert_eq!(check["fix"], Json::Null, "{check}");
}

/// A local image has no registry to ask, so the local image store answers for
/// it, without the network too.
#[test]
fn doctor_looks_a_local_image_up_in_the_local_store() {
    let sandbox = Sandbox::new();
    sandbox
        .init(&["--only", "none", "--models", "none"])
        .assert()
        .success();
    let (_temp, bin) = docker_with_local_images();
    chap_with_docker(
        &sandbox,
        &sandbox.project(),
        &bin,
        &["models", "add", "my-model:dev"],
    )
    .assert()
    .success();
    let report = json_of(&mut chap_with_docker(
        &sandbox,
        &sandbox.project(),
        &bin,
        &["--json", "doctor"],
    ));
    let check = doctor_check(&report, "image-my-model");
    assert_eq!(check["status"], "ok", "{check}");
    assert!(
        text(&check["detail"]).starts_with("my-model:dev is in the local image store"),
        "{check}"
    );
}
