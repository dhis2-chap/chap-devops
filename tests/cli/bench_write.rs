//! `chap-devops bench --write` on a chap-core that other people use, that
//! refuses, or that Ctrl-C interrupts: what the run deletes, keeps and says.

use crate::common::*;
use serde_json::{Value as Json, json};
use std::path::{Path, PathBuf};

/// The backtest that a baseline of the run wrote.
const BASELINE_BACKTEST: i64 = 9;

const BASELINES: &str = "/v1/jobs?type=run_baseline";

fn project_on(sandbox: &Sandbox, hook: Hook) -> PathBuf {
    let port = answering_chap_core_server(hook);
    sandbox
        .init(&["--models", "none", "--api-port", &port.to_string()])
        .assert()
        .success();
    sandbox.project()
}

fn write(sandbox: &Sandbox, dir: &Path, extra: &[&str]) -> assert_cmd::Command {
    let mut args = vec!["bench", "--write", "--locations", "3", "--period-type"];
    args.extend(["month", "--model", OLD_CHAPKIT_MODEL, "--backtests", "1"]);
    if !extra.contains(&"--periods") {
        args.extend(["--periods", "24"]);
    }
    args.extend_from_slice(extra);
    let mut cmd = chap_in(sandbox, dir, &args);
    cmd.env("CHAP_DEVOPS_NO_DOCKER_PROBE", "1");
    cmd
}

/// A baseline job that ended with `result`.
fn baseline(id: &str, name: &str, result: &str) -> Json {
    json!({
        "id": id, "type": "run_baseline", "name": name, "status": "SUCCESS",
        "start_time": "2026-11-13T11:00:00", "end_time": "2026-11-13T11:00:02",
        "result": result,
    })
}

/// Lists `jobs` as the baselines once the run has started its backtests, and
/// gives `rows` as the backtests they wrote: the job of row `n` is `bl-n`.
fn with_baselines(jobs: Vec<Json>, rows: Vec<Json>) -> Hook {
    let mut started = false;
    Box::new(move |method, path, _| {
        started |= path == "/v1/analytics/create-backtests";
        if method != "GET" {
            return None;
        }
        if path == BASELINES {
            let list = if started { jobs.clone() } else { Vec::new() };
            return Some((200, Json::from(list).to_string()));
        }
        if path.starts_with("/v1/jobs?ids=") && jobs.iter().any(|j| j["result"] == "null") {
            return Some((200, Json::from(jobs.clone()).to_string()));
        }
        for row in &rows {
            let id = &row["id"];
            if path == format!("/v1/jobs/bl-{id}/database_result") {
                return Some((200, json!({ "id": id }).to_string()));
            }
            if path.starts_with(&format!("/v1/analytics/evaluation-entry?backtestId={id}&")) {
                let entries = vec![json!({"value": 1.0}); BACKTEST_FORECASTS];
                return Some((200, Json::from(entries).to_string()));
            }
            if path == format!("/v1/crud/backtests/{id}") {
                return Some(match row["specificationId"].is_null() {
                    true => (500, r#"{"detail":"no"}"#.to_string()),
                    false => (200, row.to_string()),
                });
            }
        }
        None
    })
}

fn baseline_row(id: i64, dataset: i64, specification: Option<i64>) -> Json {
    let mut row: Json = serde_json::from_str(BACKTEST_ROW).expect("JSON");
    row["id"] = id.into();
    row["datasetId"] = dataset.into();
    row["specificationId"] = specification.into();
    row
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("text")
}

#[test]
fn a_write_run_never_deletes_the_baselines_of_other_people() {
    let sandbox = Sandbox::new();
    // While the run waits, another person's backtest on dataset 4242 queues
    // a baseline too.
    let dir = project_on(
        &sandbox,
        with_baselines(
            vec![
                baseline("bl-9", "baseline/persistence", "9"),
                baseline("bl-4242", "baseline/persistence", "4242"),
            ],
            vec![
                baseline_row(BASELINE_BACKTEST, TEST_DATASET, Some(2)),
                baseline_row(4242, 4242, Some(5)),
            ],
        ),
    );

    let output = write(&sandbox, &dir, &[])
        .assert()
        .success()
        .get_output()
        .clone();
    let stdout = text(&output.stdout);
    assert!(
        stdout.contains("1 of 1 baseline backtests passed"),
        "{stdout}"
    );
    assert!(
        stdout.contains(&format!(
            "deleted dataset {TEST_DATASET} and the 2 backtests the run made"
        )),
        "{stdout}"
    );
    assert_eq!(
        recorded(&sandbox, &dir)["deleted"],
        json!([
            format!("/v1/crud/backtests/{TEST_BACKTEST}"),
            format!("/v1/crud/backtests/{BASELINE_BACKTEST}"),
            format!("/v1/crud/datasets/{TEST_DATASET}"),
        ])
    );
}

#[test]
fn a_write_run_leaves_out_a_baseline_job_that_names_another_dataset() {
    let sandbox = Sandbox::new();
    let dir = project_on(
        &sandbox,
        with_baselines(
            vec![baseline("bl-1", "laos 2024/baseline/persistence", "1")],
            Vec::new(),
        ),
    );
    let value = json_of(&mut write(&sandbox, &dir, &["--json"]));
    let rows = value["backtests"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "{value}");
    assert_eq!(value["failed"], 0, "{value}");
}

#[test]
fn a_write_run_keeps_and_names_a_baseline_it_cannot_show_to_be_its_own() {
    let sandbox = Sandbox::new();
    let dir = project_on(
        &sandbox,
        with_baselines(
            vec![baseline("bl-9", "baseline/persistence", "9")],
            vec![baseline_row(BASELINE_BACKTEST, TEST_DATASET, None)],
        ),
    );
    write(&sandbox, &dir, &[])
        .assert()
        .stderr(predicates::str::contains(
            "kept the baseline backtest 9, because chap-core did not show that this run made it; \
             remove it with `chap-devops api DELETE /v1/crud/backtests/9`",
        ));
    let deleted = recorded(&sandbox, &dir)["deleted"].to_string();
    assert!(!deleted.contains("backtests/9"), "{deleted}");
}

#[test]
fn a_write_run_on_a_dataset_it_was_given_keeps_and_names_the_baselines() {
    let sandbox = Sandbox::new();
    let dir = project_on(
        &sandbox,
        with_baselines(
            vec![baseline("bl-9", "baseline/persistence", "9")],
            vec![baseline_row(BASELINE_BACKTEST, TEST_DATASET, Some(2))],
        ),
    );
    let mut cmd = chap_in(
        &sandbox,
        &dir,
        &["bench", "--write", "--model", OLD_CHAPKIT_MODEL],
    );
    cmd.args(["--backtests", "1", "--dataset", &TEST_DATASET.to_string()])
        .env("CHAP_DEVOPS_NO_DOCKER_PROBE", "1")
        .assert()
        .success()
        .stdout(predicates::str::contains(format!(
            "kept the baseline backtest 9, because other backtests on dataset {TEST_DATASET} can \
             use it; remove it with `chap-devops api DELETE /v1/crud/backtests/9`"
        )));
    assert_eq!(
        recorded(&sandbox, &dir)["deleted"],
        json!([format!("/v1/crud/backtests/{TEST_BACKTEST}")])
    );
}

#[test]
fn a_write_run_writes_nothing_when_the_list_of_baselines_cannot_be_read() {
    let sandbox = Sandbox::new();
    let dir = project_on(
        &sandbox,
        Box::new(|_, path, _| {
            (path == BASELINES).then(|| (500, r#"{"detail":"no database"}"#.to_string()))
        }),
    );
    write(&sandbox, &dir, &[])
        .assert()
        .code(1)
        .stderr(predicates::str::contains("no dataset was imported"));
    let seen = recorded(&sandbox, &dir);
    assert_eq!(seen["datasets"], json!([]));
    assert_eq!(seen["deleted"], json!([]));
}

#[test]
fn a_baseline_that_does_not_apply_is_not_a_failure() {
    let sandbox = Sandbox::new();
    let dir = project_on(
        &sandbox,
        with_baselines(
            vec![baseline("bl-1", "baseline/seasonal_median", "null")],
            Vec::new(),
        ),
    );
    write(&sandbox, &dir, &[])
        .assert()
        .success()
        .stdout(predicates::str::contains("not applicable"))
        .stdout(predicates::str::contains(
            "baselines that do not apply to this data: seasonal_median",
        ));
}

#[test]
fn the_import_time_is_the_request_and_the_job_and_not_the_poll() {
    let sandbox = Sandbox::new();
    // Every job of the stand-in took 2.5 s.
    let dir = project_on(&sandbox, Box::new(|_, _, _| None));
    let value = json_of(&mut write(&sandbox, &dir, &["--json"]));
    let seconds = |key: &str| value[key].as_f64().expect(key);
    let job = seconds("import_seconds") - seconds("import_request_seconds");
    assert!((job - 2.5).abs() < 1e-6, "{value}");
}

/// A prediction job that stores its dataset as each of `ids` and then fails.
fn failing_prediction(ids: &'static [i64]) -> Hook {
    let mut stored = String::new();
    Box::new(move |method, path, body| {
        if path.ends_with("/run") {
            let sent: Json = serde_json::from_str(body).expect("JSON");
            stored = sent["name"].as_str().expect("a name").to_string();
        }
        match (method, path) {
            ("GET", "/v1/crud/datasets") => {
                let mut rows = vec![json!({"id": 77, "name": format!("{stored}-of-another-run")})];
                rows.extend(ids.iter().map(|id| json!({"id": id, "name": stored})));
                Some((200, Json::from(rows).to_string()))
            }
            ("GET", "/v1/jobs/pr-run/logs") => {
                Some((200, json!("ValueError: no forecast").to_string()))
            }
            ("GET", "/v1/jobs/pr-run") => Some((200, json!("FAILURE").to_string())),
            _ => None,
        }
    })
}

#[test]
fn a_failed_prediction_leaves_no_dataset_behind() {
    let sandbox = Sandbox::new();
    let dir = project_on(&sandbox, failing_prediction(&[78]));
    write(&sandbox, &dir, &["--predict"]).assert().code(1);
    assert_eq!(
        recorded(&sandbox, &dir)["deleted"],
        json!([
            "/v1/crud/datasets/78",
            format!("/v1/crud/prediction-setups/{WRITE_SETUP}"),
            format!("/v1/crud/backtests/{TEST_BACKTEST}"),
            format!("/v1/crud/datasets/{TEST_DATASET}"),
        ])
    );
}

#[test]
fn a_failed_prediction_names_a_dataset_that_it_cannot_tell_apart() {
    let sandbox = Sandbox::new();
    let dir = project_on(&sandbox, failing_prediction(&[78, 79]));
    write(&sandbox, &dir, &["--predict"])
        .assert()
        .code(1)
        .stderr(predicates::str::contains(
            "`chap-devops api GET /v1/crud/datasets` lists the datasets",
        ));
    let deleted = recorded(&sandbox, &dir)["deleted"].to_string();
    assert!(!deleted.contains("datasets/7"), "{deleted}");
}

#[test]
fn predict_with_keep_names_the_rows_of_the_prediction() {
    let sandbox = Sandbox::new();
    let dir = project_on(&sandbox, Box::new(|_, _, _| None));
    write(&sandbox, &dir, &["--predict", "--keep"])
        .assert()
        .success()
        .stdout(predicates::str::contains(format!(
            "`chap-devops api DELETE /v1/crud/datasets/{WRITE_PREDICTION_DATASET}`"
        )));
}

#[test]
fn predict_refuses_less_than_two_years_before_it_writes() {
    let sandbox = Sandbox::new();
    let dir = project_on(&sandbox, Box::new(|_, _, _| None));
    write(&sandbox, &dir, &["--predict", "--periods", "23"])
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "--predict needs at least 24 months, and the dataset has 23",
        ));
    write(&sandbox, &dir, &["--predict", "--sizes", "3x24m,3x104w"])
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "--predict needs at least 105 weeks, and the dataset has 104",
        ));
    assert_eq!(recorded(&sandbox, &dir)["datasets"], json!([]));
}

#[test]
fn a_wait_that_the_clock_cannot_hold_is_refused() {
    let sandbox = Sandbox::new();
    let most = u64::MAX.to_string();
    for args in [
        &["bench", "--wait", &most][..],
        &["bench", "dataset", "--timeout", &most],
    ] {
        chap_in(&sandbox, sandbox.home.path(), args)
            .assert()
            .code(2)
            .stderr(predicates::str::contains("604800"));
    }
    // The timeout of one request has no such limit, and it does not panic.
    let port = chap_core_server();
    let url = format!("http://127.0.0.1:{port}");
    let args = ["api", "GET", "/health", "--url", &url, "--timeout", &most];
    chap_in(&sandbox, sandbox.home.path(), &args)
        .assert()
        .success();
}

#[cfg(unix)]
#[test]
fn ctrl_c_in_the_import_names_the_job_and_how_to_remove_the_dataset() {
    let sandbox = Sandbox::new();
    let pressed = CtrlC::default();
    let press = pressed.clone();
    let dir = project_on(
        &sandbox,
        Box::new(move |_, path, _| {
            (path.starts_with("/v1/jobs/ds-")).then(|| {
                press.press();
                (200, json!("STARTED").to_string())
            })
        }),
    );
    let (code, stdout, stderr) = pressed.run(&sandbox, &dir, SMALL_WRITE);
    assert_eq!(code, Some(130), "{stdout}{stderr}");
    assert!(stderr.contains("`chap-devops jobs show ds-"), "{stderr}");
    assert_eq!(stderr.matches("stopped by Ctrl-C").count(), 1, "{stderr}");
    assert!(
        stderr.contains("`chap-devops api DELETE /v1/crud/datasets/ID`"),
        "{stderr}"
    );
    assert_eq!(recorded(&sandbox, &dir)["backtests"], json!([]));
}

#[cfg(unix)]
#[test]
fn ctrl_c_in_the_wait_gives_the_time_that_passed_and_how_to_remove_the_rows() {
    let sandbox = Sandbox::new();
    let pressed = CtrlC::default();
    let press = pressed.clone();
    let dir = project_on(
        &sandbox,
        Box::new(move |_, path, _| {
            (path.starts_with("/v1/jobs/bt-")).then(|| {
                press.press();
                (200, json!("STARTED").to_string())
            })
        }),
    );
    let (code, stdout, stderr) = pressed.run(&sandbox, &dir, SMALL_WRITE);
    assert_eq!(code, Some(130), "{stdout}{stderr}");
    assert!(stderr.contains("still STARTED after "), "{stderr}");
    assert!(!stderr.contains("3600 s"), "{stderr}");
    assert!(
        stderr.contains(&format!("kept dataset {TEST_DATASET} and the backtests")),
        "{stderr}"
    );
    assert!(
        stdout.contains("`chap-devops api DELETE PATH`")
            && stdout.contains(&format!("/v1/crud/datasets/{TEST_DATASET}")),
        "{stdout}"
    );
    assert_eq!(recorded(&sandbox, &dir)["deleted"], json!([]));
}

#[cfg(unix)]
const SMALL_WRITE: &[&str] = &[
    "bench",
    "--write",
    "--locations",
    "3",
    "--periods",
    "24",
    "--period-type",
    "month",
    "--backtests",
    "1",
    "--model",
    OLD_CHAPKIT_MODEL,
];
