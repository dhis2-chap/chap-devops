//! `chap-devops update` and the enabled models: what moves, and what stays.
//! Unix only: the stand-in docker is a shell script.

#![cfg(unix)]

use crate::common::*;

const EWARS: &str = "chapkit_ewars_model";

/// A deployment with the marketplace model of a [`Hub`] enabled, and the port
/// of a hub where that model has a newer image, which runs as `user`.
fn sandbox_behind(enable: &[&str], user: &str) -> (Sandbox, std::path::PathBuf, u16) {
    let (sandbox, dir, port) = added_sandbox(Hub::new().publishing(MARKETPLACE_TAG));
    sandbox
        .online(port)
        .args(["models", "enable", EWARS])
        .args(enable)
        .assert()
        .success();
    assert_eq!(state(&dir)["models"][EWARS]["image_tag"], MARKETPLACE_TAG);
    let newer = Hub::new()
        .pinning(NEW_SHA)
        .publishing(NEW_TAG)
        .running_as(user);
    (sandbox, dir, newer.start())
}

/// A model the marketplace does not list now keeps its pin with one warning,
/// and the rest of the update goes on.
#[test]
fn a_model_that_left_the_marketplace_does_not_stop_the_update() {
    let (sandbox, dir, port) = sandbox_behind(&[], "10001:10001");
    // The hub lists no auto_arima; the frozen marketplace of the sandbox does.
    sandbox
        .models(&["enable", "auto_arima_chapkit"])
        .assert()
        .success();
    let before = state(&dir)["models"]["auto_arima_chapkit"].clone();

    let (_fake, bin, _log) = quiet_docker();
    let out = online_update(&sandbox, port, &bin, &[]).assert().success();
    let err = String::from_utf8_lossy(&out.get_output().stderr).into_owned();
    assert_eq!(err.matches("auto_arima_chapkit").count(), 2, "{err}");
    assert!(
        err.contains(
            "because the marketplace does not list it; `chap-devops models disable \
             auto_arima_chapkit` removes it"
        ),
        "{err}"
    );
    let after = state(&dir);
    assert_eq!(after["models"]["auto_arima_chapkit"], before);
    assert_eq!(after["models"][EWARS]["image_tag"], NEW_TAG);
}

/// An update keeps the user the operator set with `--user`.
#[test]
fn an_update_keeps_the_user_from_the_flag() {
    let (sandbox, dir, port) = sandbox_behind(&["--user", "1234:1234"], "10001:10001");
    let (_fake, bin, _log) = quiet_docker();
    online_update(&sandbox, port, &bin, &[]).assert().success();
    let model = &state(&dir)["models"][EWARS];
    assert_eq!(model["image_tag"], NEW_TAG);
    assert_eq!(model["user"], "1234:1234");
}

/// A dry run pulls no image, not even to ask it which ids its user has.
#[test]
fn a_dry_run_pulls_no_image_to_read_its_user() {
    let (sandbox, dir, port) = sandbox_behind(&[], "app");
    let (_fake, bin, log) = quiet_docker();
    online_update(&sandbox, port, &bin, &["--dry-run"])
        .env_remove("CHAP_DEVOPS_NO_DOCKER_PROBE")
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "runs as `app`; the update pulls the image to read its ids",
        ));
    let calls = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(
        !calls
            .lines()
            .any(|call| call.starts_with("pull") || call.starts_with("run")),
        "{calls}"
    );
    assert_eq!(state(&dir)["models"][EWARS]["image_tag"], MARKETPLACE_TAG);
}
