//! `chap-devops components enable` on a component that is already enabled: what
//! changed, and when there is nothing for `chap-devops up` to apply.

use crate::common::*;
use predicates::prelude::PredicateBooleanExt;

/// The same `--port` again changes nothing and names no apply step.
#[test]
fn the_same_port_again_changes_nothing() {
    let sandbox = Sandbox::new();
    let ogs_port = free_port().to_string();
    sandbox.init(&["--models", "none"]).assert().success();
    sandbox
        .components(&["enable", "ogs", "--port", &ogs_port])
        .assert()
        .success()
        .stdout(predicates::str::contains("run `chap-devops up` to apply"));
    sandbox
        .components(&["enable", "ogs", "--port", &ogs_port])
        .assert()
        .success()
        .stdout(predicates::str::contains(format!(
            "ogs was already enabled on http://localhost:{ogs_port}; nothing changed"
        )))
        .stdout(predicates::str::contains("chap-devops up").not());
}

/// `--read-write` on a running read-only OGS edits its config file, and a
/// `chap-devops up` after it says that the running ogs may still use the old
/// settings, with `chap-devops restart ogs` as the way out.
#[cfg(unix)]
#[test]
fn up_after_a_read_mode_change_names_the_restart() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    let api_port = free_port().to_string();
    let ogs_port = free_port().to_string();
    sandbox
        .init(&["--models", "none", "--api-port", &api_port])
        .assert()
        .success();
    sandbox
        .components(&["enable", "ogs", "--port", &ogs_port, "--read-only"])
        .assert()
        .success();
    sandbox
        .components(&["enable", "ogs", "--read-write"])
        .assert()
        .success();

    // The ogs container was created long before the config file changed.
    let (_fake, bin) = docker_with_ps_rows(&[
        r#"{"Service":"ogs","State":"running","CreatedAt":"2020-01-01 00:00:00 +0000 UTC"}"#,
    ]);
    chap_with_docker(&sandbox, &dir, &bin, &["up", "--no-preflight"])
        .assert()
        .success()
        .stderr(predicates::str::contains(
            "`ogs/geoservice.yaml` changed after the ogs container started, so ogs may \
             still use the old settings; run `chap-devops restart ogs` to apply it",
        ));
}

/// chap-core back after a disable: the models keep the host ports the
/// disable gave them, and the enable says so with the way out.
#[test]
fn chap_core_back_names_the_host_ports_the_models_keep() {
    let sandbox = Sandbox::new();
    let base = port_base();
    sandbox
        .init(&[
            "--models",
            "chapkit_ewars_model",
            "--port-base",
            &base.to_string(),
        ])
        .assert()
        .success();
    sandbox
        .components(&["disable", "chap-core"])
        .assert()
        .success()
        .stdout(predicates::str::contains(format!(
            "chapkit_ewars_model now registers nowhere and is published on \
             http://localhost:{base}"
        )));
    sandbox
        .components(&["enable", "chap-core"])
        .assert()
        .success()
        .stdout(predicates::str::contains(format!(
            "the models keep their host ports (chapkit_ewars_model on \
             http://localhost:{base}); `chap-devops models unexpose ID` removes one"
        )));
    // Once chap-core runs, an enable again does not repeat it.
    sandbox
        .components(&["enable", "chap-core"])
        .assert()
        .success()
        .stdout(predicates::str::contains("host ports").not());
}

/// `--base-url` says what it set; the same value again changes nothing.
#[test]
fn a_new_base_url_is_named_and_the_same_one_changes_nothing() {
    let sandbox = Sandbox::new();
    let ogs_port = free_port().to_string();
    sandbox.init(&["--models", "none"]).assert().success();
    sandbox
        .components(&["enable", "ogs", "--port", &ogs_port])
        .assert()
        .success();
    let args = ["enable", "ogs", "--base-url", "https://ogs.example.org"];
    sandbox
        .components(&args)
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "set the ogs base URL to https://ogs.example.org",
        ))
        .stdout(predicates::str::contains("run `chap-devops up` to apply"));
    sandbox
        .components(&args)
        .assert()
        .success()
        .stdout(predicates::str::contains("nothing changed"))
        .stdout(predicates::str::contains("base URL").not())
        .stdout(predicates::str::contains("chap-devops up").not());
}

/// `up` resumes what an interrupted backup left paused. When the unpause
/// fails, it says so with the command that tries again.
#[cfg(unix)]
#[test]
fn up_reports_a_paused_service_it_could_not_resume() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox
        .init(&["--models", "none", "--api-port", &free_port().to_string()])
        .assert()
        .success();
    let temp = tempfile::tempdir().unwrap();
    let bin = temp.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let docker = bin.join("docker");
    std::fs::write(
        &docker,
        "#!/bin/sh\ncase \"$*\" in\n\
         *' ps '*) printf '{\"Service\":\"chap\",\"State\":\"paused\"}\\n'; exit 0;;\n\
         *' unpause '*) echo 'Error: daemon said no' >&2; exit 1;;\n\
         esac\nexit 0\n",
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    chap_with_docker(&sandbox, &dir, &bin, &["up", "--no-preflight"])
        .assert()
        .stderr(predicates::str::contains(
            "could not resume chap (exit 1: Error: daemon said no); run \
             `chap-devops docker run -- unpause chap`",
        ));
}

/// `ogs/geoservice.yaml` with a `storage` value of the operator's own keeps it,
/// so the command does not say that OGS now uses the store.
#[test]
fn enable_s3_warns_about_a_storage_value_that_stays() {
    let sandbox = Sandbox::new();
    sandbox
        .init(&["--models", "none", "--with", "ogs"])
        .assert()
        .success();
    let config = sandbox.project().join("ogs/geoservice.yaml");
    for own in [
        "id: mine\nstorage:\n  backend: local\n",
        "id: mine\nstorage: {backend: s3, bucket: theirs}\n",
    ] {
        std::fs::write(&config, own).expect("geoservice.yaml");
        sandbox
            .components(&["enable", "s3"])
            .assert()
            .success()
            .stderr(predicates::str::contains(
                "`ogs/geoservice.yaml` has a `storage` value of your own, so OGS does not use the \
                 S3 store; to use the store, replace the value with `storage: {backend: s3, \
                 bucket: ogs,",
            ))
            .stderr(predicates::str::contains("OGS keeps its datasets").not());
        assert_eq!(read(&config), own);
    }

    // A block that names the store uses it.
    std::fs::write(
        &config,
        "id: mine\nstorage:\n  backend: s3\n  endpoint: http://s3:9000\n",
    )
    .expect("geoservice.yaml");
    sandbox
        .components(&["enable", "s3"])
        .assert()
        .success()
        .stderr(predicates::str::contains("storage").not());
}

/// Docker marks a paused container unhealthy until its next health check, and
/// compose then refuses to start what depends on it, so `up` waits first.
#[cfg(unix)]
#[test]
fn up_waits_for_the_health_check_of_what_it_resumed() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox
        .init(&["--models", "none", "--api-port", &free_port().to_string()])
        .assert()
        .success();
    let state = tempfile::tempdir().unwrap();
    let at = state.path().display();
    // Paused, then unhealthy for one answer after the unpause, then healthy.
    let row = "{\"Service\":\"chap\",\"State\":\"%s\",\"Health\":\"%s\"}";
    let (_fake, bin) = docker_script(&format!(
        "*' unpause '*) touch {at}/resumed; exit 0;;\n\
         *' ps '*) if [ ! -e {at}/resumed ]; then printf '{row}' paused unhealthy; \
         elif [ ! -e {at}/checked ]; then touch {at}/checked; printf '{row}' running unhealthy; \
         else touch {at}/healthy; printf '{row}' running healthy; fi; exit 0;;\n\
         *' up '*) [ -e {at}/healthy ] || echo 'dependency failed to start' >&2; exit 0;;"
    ));
    chap_with_docker(&sandbox, &dir, &bin, &["up", "--no-preflight"])
        .assert()
        .stdout(predicates::str::contains("resuming chap, left paused"))
        .stderr(predicates::str::contains("dependency failed to start").not());
    assert!(state.path().join("healthy").exists());
}
