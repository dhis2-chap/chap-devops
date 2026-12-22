//! `chap-devops bench --sizes` and `--workers`: what a run of the series
//! tells the whole, and the state of the deployment after a run that failed
//! or that Ctrl-C ended. A fake docker logs every call.

#![cfg(unix)]

use crate::common::*;
use serde_json::json;
use std::path::{Path, PathBuf};

fn project_on(sandbox: &Sandbox, hook: Hook) -> PathBuf {
    let port = answering_chap_core_server(hook);
    sandbox
        .init(&["--models", "none", "--api-port", &port.to_string()])
        .assert()
        .success();
    let dir = sandbox.project();
    // A chap-core that can run more than one API worker.
    let base = dir.join("compose.yml");
    let text = std::fs::read_to_string(&base).expect("compose.yml");
    std::fs::write(&base, format!("{text}\n# WEB_CONCURRENCY\n")).expect("compose.yml");
    dir
}

/// A `docker` that logs each call, shows two gunicorn workers, and runs
/// `cases`, the arms of a shell `case` on its arguments, first.
fn docker_with(cases: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (temp, bin, log) = quiet_docker();
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{log}'\ncase \"$*\" in\n{cases}\n\
         *' ps '*) echo '{{\"Service\":\"chap\",\"State\":\"running\"}}';;\n  *' top '*) cat <<'TOP'\n\
         SERVICE  #  UID  PID  PPID  C  STIME  TTY  TIME  CMD\n\
         chap  1  1000  10  9  0  11:01  ?  00:00:00  /sbin/docker-init -- gunicorn\n\
         chap  1  1000  11  10  0  11:01  ?  00:00:00  python gunicorn\n\
         chap  1  1000  20  11  0  11:01  ?  00:00:00  python gunicorn\n\
         chap  1  1000  21  11  0  11:01  ?  00:00:00  python gunicorn\n\
         TOP\n  ;;\nesac\nexit 0\n",
        log = log.display()
    );
    std::fs::write(bin.join("docker"), script).expect("the fake docker");
    (temp, bin, log)
}

fn api_workers(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join(".env"))
        .expect("the .env")
        .lines()
        .find_map(|l| l.strip_prefix("CHAP_API_WORKERS=").map(str::to_string))
}

const TIME_ONE_PAGE: &[&str] = &["bench", "--page", "benchmark", "--repeat", "1"];

#[test]
fn a_series_with_a_failed_run_says_why_and_exits_with_one() {
    let sandbox = Sandbox::new();
    let dir = project_on(&sandbox, Box::new(|_, _, _| None));
    let mut cmd = chap_in(&sandbox, &dir, &["bench", "--write", "--backtests", "1"]);
    cmd.args(["--model", FAILING_MODEL, "--sizes", "3x12m,4x10m"])
        .env("CHAP_DEVOPS_NO_DOCKER_PROBE", "1")
        .assert()
        .code(1)
        .stdout(predicates::str::contains("ran 2 of 2 sizes"))
        .stdout(predicates::str::contains("slowest job, queue + run"))
        .stderr(predicates::str::contains(format!(
            "size 3x12m: backtest 1 of {FAILING_MODEL}"
        )))
        .stderr(predicates::str::contains(format!(
            "size 4x10m: backtest 1 of {FAILING_MODEL}"
        )));
}

#[test]
fn ctrl_c_in_a_workers_series_sets_the_count_back() {
    let sandbox = Sandbox::new();
    let pressed = CtrlC::default();
    let press = pressed.clone();
    let dir = project_on(
        &sandbox,
        Box::new(move |_, path, _| {
            if path.starts_with("/v1/crud/backtest-specifications/") {
                press.press();
            }
            None
        }),
    );
    let (_temp, bin, _log) = docker_with("");
    let before = api_workers(&dir);

    let mut args = TIME_ONE_PAGE.to_vec();
    args.extend(["--workers", "2,1"]);
    let (code, stdout, stderr) = pressed.run_with(&sandbox, &dir, &args, Some(&bin));
    assert_eq!(code, Some(130), "{stdout}{stderr}");
    assert!(stderr.contains("stopped by Ctrl-C"), "{stderr}");
    assert!(stdout.contains("set back to 1"), "{stdout}");
    assert_ne!(api_workers(&dir).as_deref(), Some("2"), "was {before:?}");
}

#[test]
fn a_workers_series_that_cannot_set_the_count_back_exits_with_one() {
    let sandbox = Sandbox::new();
    let dir = project_on(&sandbox, Box::new(|_, _, _| None));
    // The first `up` sets the count, and the second one fails.
    let (temp, bin, _log) = docker_with("");
    let flag = temp.path().join("up-once");
    let script = std::fs::read_to_string(bin.join("docker")).expect("the script");
    let arm = format!(
        "case \"$*\" in *' up '*) [ -e '{0}' ] && exit 1; touch '{0}';; esac\n",
        flag.display()
    );
    std::fs::write(
        bin.join("docker"),
        script.replacen("#!/bin/sh\n", &format!("#!/bin/sh\n{arm}"), 1),
    )
    .expect("the fake docker");

    let mut args = TIME_ONE_PAGE.to_vec();
    args.extend(["--workers", "2"]);
    let output = chap_with_docker(&sandbox, &dir, &bin, &args)
        .env("CHAP_DEVOPS_NO_DOCKER_PROBE", "1")
        .assert()
        .code(1)
        .get_output()
        .clone();
    let stdout = String::from_utf8(output.stdout).expect("text");
    assert!(
        stdout.contains("ran the same bench with 1 of 1"),
        "{stdout}"
    );
    assert!(!stdout.contains("set back to"), "{stdout}");
}

#[test]
fn a_fresh_database_that_fails_starts_chap_core_again() {
    let sandbox = Sandbox::new();
    let dir = project_on(&sandbox, Box::new(|_, _, _| None));
    let (_temp, bin, log) = docker_with("  *'DROP DATABASE'*) echo 'psql: no' >&2; exit 1;;");
    let mut args = vec!["bench", "--write", "--fresh-database"];
    args.extend(["--model", OLD_CHAPKIT_MODEL]);
    chap_with_docker(&sandbox, &dir, &bin, &args)
        .env("CHAP_DEVOPS_NO_DOCKER_PROBE", "1")
        .assert()
        .code(1)
        .stderr(predicates::str::contains(
            "`chap` and `worker` were started again",
        ));
    let calls = std::fs::read_to_string(&log).expect("the docker log");
    assert!(calls.contains("start chap worker"), "{calls}");
    assert_eq!(recorded(&sandbox, &dir)["datasets"], json!([]));

    // And when they do not start either, the way out.
    let (_temp, bin, _log) =
        docker_with("  *'DROP DATABASE'*) exit 1;;\n  *' start chap worker'*) exit 1;;");
    chap_with_docker(&sandbox, &dir, &bin, &args)
        .env("CHAP_DEVOPS_NO_DOCKER_PROBE", "1")
        .assert()
        .code(1)
        .stderr(predicates::str::contains("run `chap-devops up`"));
}

#[test]
fn resources_without_a_container_of_the_deployment_is_said() {
    let sandbox = Sandbox::new();
    let dir = project_on(&sandbox, Box::new(|_, _, _| None));
    let (_temp, bin, _log) = quiet_docker();
    let mut args = TIME_ONE_PAGE.to_vec();
    args.push("--resources");
    chap_with_docker(&sandbox, &dir, &bin, &args)
        .assert()
        .success()
        .stderr(predicates::str::contains(
            "--resources gave no numbers, because docker gave no container of this deployment",
        ));
}
