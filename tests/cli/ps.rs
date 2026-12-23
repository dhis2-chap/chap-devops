//! `chap-devops ps` and `chap-devops status` when something cannot be asked: docker, or
//! one of the groups. Unix only: the stand-in docker is a shell script.

#![cfg(unix)]

use crate::common::*;
use predicates::prelude::PredicateBooleanExt;
use serde_json::Value as Json;
use std::path::Path;

/// Two groups with one model each, `default` and `trial`.
fn two_groups(sandbox: &Sandbox) {
    let (_fake, bin) = docker_running_services(&["chapkit-ewars-model", "auto-arima-chapkit"]);
    let cwd = sandbox.home.path();
    let start = |args: &[&str]| run_json(sandbox, cwd, &bin, args);
    start(&["run", "chapkit_ewars_model", "--no-wait"]);
    start(&["run", "auto_arima_chapkit", "--group", "trial", "--no-wait"]);
}

/// The state of each model that `ps` lists, and its warnings.
fn states(sandbox: &Sandbox, bin: &Path) -> (Vec<(String, String)>, Vec<String>) {
    let doc = run_json(sandbox, sandbox.home.path(), bin, &["ps"]);
    let text = |value: &Json| value.as_str().unwrap_or_default().to_string();
    let models = doc["models"].as_array().expect("a list");
    let messages = doc["messages"].as_array().expect("messages");
    (
        models
            .iter()
            .map(|row| (text(&row["id"]), text(&row["state"])))
            .collect(),
        messages
            .iter()
            .filter(|line| line["level"] == "warning")
            .map(|line| text(&line["text"]))
            .collect(),
    )
}

/// `not running` is a claim about the containers, and a docker that hangs
/// supports no claim. It is asked once, not once for each group.
#[test]
fn ps_says_unknown_when_docker_does_not_answer() {
    let sandbox = Sandbox::new();
    two_groups(&sandbox);
    let (_fake, bin) = docker_script("*' ps '*) sleep 20;;");

    let mut ps = chap_with_docker(&sandbox, sandbox.home.path(), &bin, &["ps"]);
    ps.env("CHAP_DEVOPS_DOCKER_QUERY_SECONDS", "1");
    let began = std::time::Instant::now();
    ps.assert()
        .success()
        .stdout(predicates::str::contains("unknown").count(2))
        .stdout(predicates::str::contains("not running").not())
        .stderr(predicates::str::contains("warning: ").count(1))
        .stderr(predicates::str::contains(
            "warning: could not ask docker about the models: `docker compose ps -a --format json` did \
             not answer within 1 seconds",
        ));
    assert!(began.elapsed() < std::time::Duration::from_secs(15));
}

/// One group that docker refuses, or whose state cannot be read, does not hide
/// the other one.
#[test]
fn ps_lists_the_other_groups_when_one_cannot_be_asked() {
    let sandbox = Sandbox::new();
    two_groups(&sandbox);
    let (_fake, bin) = docker_script(
        "*'run/trial/'*' ps '*) echo 'trial is broken' >&2; exit 1;;\n\
         *' ps '*) echo '{\"Service\":\"chapkit-ewars-model\",\"State\":\"running\"}'; exit 0;;",
    );
    let (models, warnings) = states(&sandbox, &bin);
    assert_eq!(
        models[0].1, "running, not answering",
        "{models:?} {warnings:?}"
    );
    assert_eq!(
        models[1],
        ("auto_arima_chapkit".to_string(), "unknown".to_string())
    );
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("the models of group trial"),
        "{warnings:?}"
    );
    assert!(warnings[0].contains("trial is broken"), "{warnings:?}");

    let state = data(&sandbox).join("run/trial/.chap-devops/project.yaml");
    std::fs::write(&state, "{ not yaml").unwrap();
    let (models, warnings) = states(&sandbox, &bin);
    assert_eq!(models.len(), 1, "{models:?}");
    assert_eq!(models[0].0, "chapkit_ewars_model");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].starts_with("could not read the models of group trial: "),
        "{warnings:?}"
    );
}

/// `status` uses the same word, and does not say that nothing runs.
#[test]
fn status_says_unknown_when_docker_cannot_be_asked() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox
        .init(&["--only", "ogs", "--models", "chapkit_ewars_model"])
        .assert()
        .success();
    let (_fake, bin) = docker_script("*) echo 'no daemon' >&2; exit 1;;");
    chap_with_docker(&sandbox, &dir, &bin, &["status"])
        .assert()
        .failure()
        .stdout(predicates::str::contains("unknown").count(2))
        .stdout(predicates::str::contains(
            "chap-devops does not know what runs in this deployment",
        ))
        .stdout(predicates::str::contains("nothing in this deployment is running").not())
        .stderr(predicates::str::contains("warning: ").count(1))
        .stderr(predicates::str::contains("no daemon"));
}

/// A group that cannot be read does not keep the others from a stop, and `ps`
/// does not say that nothing runs when it could read nothing.
#[test]
fn stop_goes_on_when_one_group_cannot_be_read() {
    let sandbox = Sandbox::new();
    two_groups(&sandbox);
    let (_fake, bin) = docker_running_services(&["chapkit-ewars-model"]);
    let broken = data(&sandbox).join("run/trial/.chap-devops/project.yaml");
    std::fs::write(&broken, "{ not yaml").unwrap();

    let cwd = sandbox.home.path();
    chap_with_docker(&sandbox, cwd, &bin, &["stop", "chapkit_ewars_model"])
        .assert()
        .success()
        .stdout(predicates::str::contains("stopped chapkit_ewars_model"))
        .stderr(predicates::str::contains(
            "warning: could not read group trial: ",
        ));
    chap_with_docker(&sandbox, cwd, &bin, &["stop", "auto_arima_chapkit"])
        .assert()
        .failure()
        .stderr(predicates::str::contains("could not read group trial: "))
        .stderr(predicates::str::contains("is not running in any"));
    // The models of the unread group can still run, so this is no success.
    chap_with_docker(&sandbox, cwd, &bin, &["--json", "stop", "--all"])
        .assert()
        .failure()
        .stdout(predicates::str::contains("\"ok\": false"));

    let other = data(&sandbox).join("run/default/.chap-devops/project.yaml");
    std::fs::write(&other, "{ not yaml").unwrap();
    chap_with_docker(&sandbox, cwd, &bin, &["ps"])
        .assert()
        .success()
        .stdout(predicates::str::contains("no model runs").not())
        .stderr(predicates::str::contains("could not read the models of group").count(2));
}
