//! What `chap-devops chap` leaves behind: the model that it started stops, or
//! is named, on each way out of the run. Against the stand-in `docker` of
//! [`crate::chap`], so Unix only.
#![cfg(unix)]

use crate::chap::{chap_run, deployment, fake_docker, value_of, workdir};
use crate::common::*;
use predicates::prelude::PredicateBooleanExt;
use std::path::Path;

/// The arguments of an eval with the model of [`deployment`] and `--stop`.
const EVAL_AND_STOP: [&str; 5] = [
    "chap",
    "--stop",
    "eval",
    "--model-name",
    "chapkit_ewars_model",
];

/// How many times the calls in `log` stop the compose service `service`.
fn stops(log: &Path, service: &str) -> usize {
    let calls = std::fs::read_to_string(log).unwrap_or_default();
    let stop = format!(" stop {service}");
    calls.lines().filter(|line| line.ends_with(&stop)).count()
}

#[test]
fn stop_stops_what_the_run_started_and_nothing_that_ran_before() {
    let sandbox = Sandbox::new();
    let (dir, _project, service) = deployment(&sandbox);
    let (_temp, bin, log) = fake_docker();
    let args = [
        "chap",
        "--stop",
        "eval",
        "--model-name",
        "chapkit_ewars_model",
    ];

    chap_with_docker(&sandbox, &dir, &bin, &args)
        .env("NETWORK_UP", "1")
        .env("CORE_HERE", "1")
        .assert()
        .success()
        .stderr(predicates::str::contains(format!(
            "stopped {service}, as --stop asked"
        )));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains(&format!(" stop {service}")), "{calls}");

    // Running already: nothing is started, and --stop leaves it alone.
    let (_temp, bin, log) = fake_docker();
    chap_with_docker(&sandbox, &dir, &bin, &args)
        .env("NETWORK_UP", "1")
        .env("CORE_HERE", "1")
        .env("RUNNING", &service)
        .assert()
        .success()
        .stderr(predicates::str::contains("starting").not())
        .stderr(predicates::str::contains(
            "chapkit_ewars_model ran before this run, so --stop left it running",
        ));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(!calls.contains(" up "), "{calls}");
    assert!(!calls.contains(" stop "), "{calls}");
}

/// A model that does not answer, and a chap that fails, end the run with an
/// error, and the model stops all the same.
#[test]
fn stop_stops_the_model_when_the_run_fails() {
    let sandbox = Sandbox::new();
    let (dir, _project, service) = deployment(&sandbox);
    let stopped = format!("stopped {service}, as --stop asked");

    let (_temp, bin, log) = fake_docker();
    let mut args = vec!["chap", "--timeout", "1"];
    args.extend_from_slice(&EVAL_AND_STOP[1..]);
    chap_with_docker(&sandbox, &dir, &bin, &args)
        .env("NETWORK_UP", "1")
        .env("CORE_HERE", "1")
        .env("PROBE_EXIT", "7")
        .assert()
        .code(2)
        .stderr(predicates::str::contains("did not answer on"))
        .stderr(predicates::str::contains(&stopped));
    assert_eq!(stops(&log, &service), 1);

    for (variable, code) in [("CHAP_EXIT", 3), ("UP_EXIT", 1)] {
        let (_temp, bin, log) = fake_docker();
        chap_with_docker(&sandbox, &dir, &bin, &EVAL_AND_STOP)
            .env("NETWORK_UP", "1")
            .env("CORE_HERE", "1")
            .env(variable, code.to_string())
            .assert()
            .code(code)
            .stderr(predicates::str::contains(&stopped));
        assert_eq!(stops(&log, &service), 1, "{variable}");
    }
}

/// Ctrl-C and SIGTERM, sent to chap-devops alone, at each step from the start
/// of the model to the run of chap.
#[test]
fn stop_stops_the_model_on_a_signal() {
    let sandbox = Sandbox::new();
    let (dir, _project, service) = deployment(&sandbox);
    for signal in ["INT", "TERM"] {
        for step in ["up", "probe", "run"] {
            let (_temp, bin, log) = fake_docker();
            chap_with_docker(&sandbox, &dir, &bin, &EVAL_AND_STOP)
                .env("NETWORK_UP", "1")
                .env("CORE_HERE", "1")
                .env("SIGNAL", signal)
                .env("SIGNAL_AT", step)
                .env("CHAP_EXIT", "137")
                .assert()
                .code(130)
                .stderr(predicates::str::contains(format!(
                    "stopped {service}, as --stop asked"
                )));
            assert_eq!(stops(&log, &service), 1, "{signal} at {step}");
            let calls = std::fs::read_to_string(&log).unwrap();
            // chap runs in a container of its own, which the signal to
            // chap-devops alone does not reach.
            match step {
                "run" => {
                    let run = chap_run(&log);
                    let name = value_of(&run, "--name").expect("a container name");
                    assert!(calls.contains(&format!("\nstop {name}")), "{calls}");
                }
                _ => assert!(!calls.contains("run --rm -i"), "chap ran: {calls}"),
            }
        }
    }
}

/// Without `--stop`, a run that ends early says that the model still runs.
#[test]
fn a_model_that_still_runs_is_named_on_a_signal() {
    let sandbox = Sandbox::new();
    let (dir, _project, service) = deployment(&sandbox);
    let (_temp, bin, log) = fake_docker();
    chap_with_docker(
        &sandbox,
        &dir,
        &bin,
        &["chap", "eval", "--model-name", "chapkit_ewars_model"],
    )
    .env("NETWORK_UP", "1")
    .env("CORE_HERE", "1")
    .env("STARTS", &service)
    .env("SIGNAL", "INT")
    .env("SIGNAL_AT", "up")
    .assert()
    .code(130)
    .stderr(predicates::str::contains(format!(
        "{service} keeps running for the next run"
    )))
    .stderr(predicates::str::contains("chap was not started"));
    assert_eq!(stops(&log, &service), 0);
}

/// The checks come before the start, so a run that cannot work starts nothing.
#[test]
fn a_refused_run_and_a_run_for_help_start_no_model() {
    let sandbox = Sandbox::new();
    let (dir, _project, _service) = deployment(&sandbox);
    let (_temp, bin, log) = fake_docker();
    let with = |more: &[&'static str]| {
        let mut args = EVAL_AND_STOP.to_vec();
        args.extend_from_slice(more);
        let mut cmd = chap_with_docker(&sandbox, &dir, &bin, &args);
        cmd.env("NETWORK_UP", "1").env("CORE_HERE", "1");
        cmd
    };

    with(&["--output-file", "/dev/null/new/x.nc"])
        .assert()
        .code(1)
        .stderr(predicates::str::contains("creating /dev/null"));
    with(&["--help"])
        .assert()
        .success()
        .stderr(predicates::str::contains("starting").not());
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(!calls.contains(" up "), "{calls}");
}

/// Outside a deployment, the model starts in the `chap-devops run` group. One
/// that does not answer stays in the group, and `--stop` takes it out again.
#[test]
fn stop_takes_a_marketplace_model_out_of_the_group() {
    let sandbox = Sandbox::new();
    let work = workdir(&sandbox);
    let (_temp, bin, log) = fake_docker();
    let mut args = vec!["chap", "--timeout", "1"];
    args.extend_from_slice(&EVAL_AND_STOP[1..]);
    chap_with_docker(&sandbox, &work, &bin, &args)
        .env("NETWORK_UP", "1")
        .env("STARTS", "chapkit-ewars-model")
        .assert()
        .failure()
        .stderr(predicates::str::contains(
            "stopped chapkit_ewars_model, as --stop asked, and removed its container",
        ));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains(" up -d "), "{calls}");
    assert!(!calls.contains("run --rm -i"), "chap ran: {calls}");
    let group = sandbox.cache.path().join("data/run/default");
    let models = std::fs::read_to_string(group.join(".chap-devops/models.yaml")).unwrap();
    assert!(!models.contains("chapkit_ewars_model"), "{models}");
}
