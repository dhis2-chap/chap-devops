//! The image of a `chap-devops chap` run, and what the run mounts in it: which
//! of the two images, when it is pulled, and which directories. Against the
//! stand-in `docker` of [`crate::chap`], so Unix only.
#![cfg(unix)]

use crate::chap::{chap_run, chap_that_pulls, fake_docker, value_of, workdir};
use crate::common::*;
use predicates::prelude::PredicateBooleanExt;

const R_MODEL: &str = "https://github.com/dhis2-chap/minimalist_example_r";

/// An image this docker does not have is pulled before the run, through
/// compose, and a pull that fails stops before `docker run`.
///
/// With `--offline` nothing is pulled. The tag is given, so no release is
/// asked for.
#[test]
fn a_missing_image_is_pulled_before_the_run() {
    let sandbox = Sandbox::new();
    let work = workdir(&sandbox);
    let (_temp, bin, log) = fake_docker();
    let online = || {
        let args = ["chap", "--tag", "v2.3.1", "eval", "--help"];
        let mut cmd = chap_that_pulls(&sandbox, &work, &bin, &args);
        cmd.env("GONE", "1");
        cmd
    };

    online().assert().success();
    let calls = std::fs::read_to_string(&log).unwrap();
    let pull = calls
        .find(r#"{"services":{"pull":{"image":"ghcr.io/dhis2-chap/chap-core:v2.3.1","platform":"linux/amd64"}}}"#)
        .unwrap_or_else(|| panic!("no pull in:\n{calls}"));
    let run = calls.find("run --rm -i").expect("a run");
    assert!(pull < run, "{calls}");

    // A pull that fails is said as such, and nothing runs.
    std::fs::write(&log, "").unwrap();
    online()
        .env("PULL_EXIT", "1")
        .assert()
        .failure()
        .stderr(predicates::str::contains(
            "could not pull ghcr.io/dhis2-chap/chap-core:v2.3.1; the message from docker is above",
        ));
    assert!(
        !std::fs::read_to_string(&log)
            .unwrap()
            .contains("run --rm -i")
    );

    // An image that is here is not pulled, and with --offline nothing is.
    std::fs::write(&log, "").unwrap();
    online().env_remove("GONE").assert().success();
    chap_with_docker(&sandbox, &work, &bin, &["chap", "eval", "--help"])
        .assert()
        .success();
    assert!(
        !std::fs::read_to_string(&log)
            .unwrap()
            .contains("chap-devops-pull")
    );
}

/// A deployment without chap-core has no worker image, so a run that needs
/// no R takes the core image there too, and pulls nothing large.
#[test]
fn a_run_takes_the_image_that_is_already_here() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox
        .init(&["--only", "none", "--models", "none"])
        .assert()
        .success();
    let tag = state(&dir)["chap_image_tag"].as_str().unwrap().to_string();
    let (_temp, bin, log) = fake_docker();
    chap_with_docker(&sandbox, &dir, &bin, &["chap", "eval", "--help"])
        .env("CORE_HERE", "1")
        .assert()
        .success();
    let args = chap_run(&log);
    assert!(
        args.contains(&format!("ghcr.io/dhis2-chap/chap-core:{tag}")),
        "{args:?}"
    );
}

/// The probe of a chapkit URL runs in the chap image, so the pull comes first:
/// it shows its progress, and one that fails is not a model that does not
/// answer.
#[test]
fn the_image_is_pulled_before_the_model_is_asked_for_an_answer() {
    let sandbox = Sandbox::new();
    let work = workdir(&sandbox);
    let eval = [
        "chap",
        "--tag",
        "v9.9.9",
        "eval",
        "--model-name",
        "http://models.example.org",
    ];
    let (_temp, bin, log) = fake_docker();
    chap_that_pulls(&sandbox, &work, &bin, &eval)
        .assert()
        .success();
    let calls = std::fs::read_to_string(&log).unwrap();
    let pull = calls.find("chap-devops-pull").expect("a pull");
    let probe = calls.find("run --rm --platform").expect("a probe");
    assert!(pull < probe, "{calls}");

    let (_temp, bin, log) = fake_docker();
    chap_that_pulls(&sandbox, &work, &bin, &eval)
        .env("PULL_EXIT", "1")
        .env("PROBE_EXIT", "125")
        .assert()
        .code(1)
        .stderr(predicates::str::contains(
            "could not pull ghcr.io/dhis2-chap/chap-core:v9.9.9",
        ))
        .stderr(predicates::str::contains("is not running").not());
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(!calls.contains("run --rm --platform"), "{calls}");
}

#[test]
fn offline_stops_when_the_image_is_not_here_and_docker_never_pulls_it() {
    let sandbox = Sandbox::new();
    let work = workdir(&sandbox);
    for command in ["chap", "chapkit"] {
        let (_temp, bin, log) = fake_docker();
        chap_with_docker(&sandbox, &work, &bin, &[command, "--tag", "v9.9.9", "x"])
            .assert()
            .code(1)
            .stderr(predicates::str::contains(
                "--offline pulls nothing, and this docker does not have \
                 ghcr.io/dhis2-chap/chap-core:v9.9.9; run this once without --offline",
            ));
        let calls = std::fs::read_to_string(&log).unwrap();
        assert!(!calls.contains("run --rm"), "{calls}");
        assert!(!calls.contains("chap-devops-pull"), "{calls}");

        chap_with_docker(&sandbox, &work, &bin, &[command, "--tag", "v2.3.1", "x"])
            .assert()
            .success();
        assert_eq!(value_of(&chap_run(&log), "--pull"), Some("never"));
    }
}

/// A model that chap runs itself needs uv and R, wherever it is named: the
/// worker image, and the same checks as for `--model-name`.
#[test]
fn a_model_of_a_project_or_an_ensemble_runs_in_the_worker_image() {
    let sandbox = Sandbox::new();
    let work = workdir(&sandbox);
    let worker = "ghcr.io/dhis2-chap/chap-worker:v2.2.0".to_string();

    let (_temp, bin, log) = fake_docker();
    let ensemble = ["chap", "evaluate-ensemble", "--base-model-names", R_MODEL];
    chap_with_docker(&sandbox, &work, &bin, &ensemble)
        .assert()
        .success();
    assert!(chap_run(&log).contains(&worker));

    std::fs::write(work.join("chap.yaml"), format!("model_name: {R_MODEL}\n")).unwrap();
    let (_temp, bin, log) = fake_docker();
    chap_with_docker(&sandbox, &work, &bin, &["chap", "eval"])
        .assert()
        .success();
    let run = chap_run(&log);
    assert!(run.contains(&worker), "{run:?}");
    assert!(!run.contains(&"--model-name".to_string()), "{run:?}");

    for (model, message) in [
        (
            "http://localhost:5001",
            "in the container `localhost` is the container itself",
        ),
        (
            "./nowhere",
            "`./nowhere`, the `model_name` in `chap.yaml`, is not a directory here",
        ),
    ] {
        std::fs::write(work.join("chap.yaml"), format!("model_name: {model}\n")).unwrap();
        chap_with_docker(&sandbox, &work, &bin, &["chap", "eval"])
            .assert()
            .code(2)
            .stderr(predicates::str::contains(message));
    }
}

#[test]
fn a_docker_image_as_the_model_is_refused_with_what_works() {
    let sandbox = Sandbox::new();
    let work = workdir(&sandbox);
    let (_temp, bin, log) = fake_docker();
    chap_with_docker(
        &sandbox,
        &work,
        &bin,
        &["chap", "eval", "--model-name", "docker://ghcr.io/o/m:1"],
    )
    .assert()
    .code(2)
    .stderr(predicates::str::contains(
        "chap cannot start `docker://ghcr.io/o/m:1` in the container, which has no docker command",
    ))
    .stderr(predicates::str::contains("--model-name auto_arima_chapkit"));
    let calls = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(!calls.contains("run --rm -i"), "{calls}");
}

#[test]
fn plot_dataset_runs_with_an_output_file() {
    let sandbox = Sandbox::new();
    let work = workdir(&sandbox);
    let (_temp, bin, log) = fake_docker();
    let plot = ["chap", "plot-dataset", "d.csv", "--output-file", "p.html"];
    chap_with_docker(&sandbox, &work, &bin, &plot)
        .env("WRITE", "p.html")
        .assert()
        .success()
        .stderr(predicates::str::contains("chap finished; it wrote p.html"));
    assert!(chap_run(&log).contains(&"plot-dataset".to_string()));
}

/// chap reads and writes files beside the ones it is given, so a file that is
/// there already is not mounted alone.
#[test]
fn a_file_outside_the_current_directory_is_mounted_with_its_directory() {
    let sandbox = Sandbox::new();
    let work = workdir(&sandbox);
    let ext = std::fs::canonicalize(sandbox.home.path())
        .unwrap()
        .join("ext");
    std::fs::create_dir_all(&ext).unwrap();
    std::fs::write(ext.join("laos.csv"), "").unwrap();
    let mounted = format!("{0}:{0}", ext.display());
    for args in [
        ["chap", "eval", "--dataset-csv", "../ext/laos.csv"],
        ["chapkit", "x", "--config-file", "../ext/laos.csv"],
    ] {
        let (_temp, bin, log) = fake_docker();
        chap_with_docker(&sandbox, &work, &bin, &args)
            .assert()
            .success();
        let run = chap_run(&log);
        assert!(run.contains(&mounted), "{run:?}");
    }
}
