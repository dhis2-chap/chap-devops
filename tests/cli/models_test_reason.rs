//! `chap-devops models test`: a run with no result to show is a failure or a
//! skip that says why, and never a pass.

use crate::common::*;
use serde_json::Value as Json;

/// The report of `models test MODEL --backtest` against the chap-core at
/// `port`, and what that chap-core was asked to delete.
fn backtest(port: u16) -> (Json, Vec<String>) {
    let sandbox = Sandbox::new();
    sandbox
        .init(&[
            "--models",
            "chapkit_ewars_model",
            "--api-port",
            &port.to_string(),
        ])
        .assert()
        .success();
    let dir = sandbox.project();
    let args = ["--json", "models", "test", "chapkit_ewars_model"];
    let report = json_of(chap_in(&sandbox, &dir, &args).arg("--backtest"));
    let deleted = recorded(&sandbox, &dir)["deleted"]
        .as_array()
        .expect("the deleted rows")
        .iter()
        .map(|path| path.as_str().expect("a path").to_string())
        .collect();
    (report, deleted)
}

/// chap-core writes `null` for a score that it could not compute.
#[test]
fn a_backtest_without_scores_fails() {
    for metrics in [r#"{"crps":null,"mae":null,"rmse":null}"#, "{}", "null"] {
        let (report, deleted) = backtest(scoring_chap_core_server(metrics, false));
        let row = &report["models"][0];
        assert_eq!(row["result"], "fail", "{metrics}: {report}");
        assert_eq!(
            row["summary"],
            "the backtest finished, and chap-core gave it no scores"
        );
        assert_eq!(
            row["detail"],
            "run `chap-devops jobs logs bt-chapkit-ewars-model`"
        );
        assert_eq!(
            deleted,
            [
                format!("/v1/crud/backtests/{TEST_BACKTEST}"),
                format!("/v1/crud/datasets/{TEST_DATASET}"),
            ]
        );
    }
}

/// A backtest that cannot be found is not a pass either, and it is named with
/// its dataset, because neither is removed.
#[test]
fn a_backtest_that_chap_core_does_not_name_is_left_behind_by_name() {
    let (report, deleted) = backtest(scoring_chap_core_server("{}", true));
    let row = &report["models"][0];
    assert_eq!(row["result"], "skip", "{report}");
    let detail = row["detail"].as_str().expect("a detail");
    assert!(
        detail.contains("run `chap-devops jobs show bt-chapkit-ewars-model`"),
        "{detail}"
    );
    assert!(
        detail.contains(&format!("and dataset {TEST_DATASET} were left behind")),
        "{detail}"
    );
    assert!(deleted.is_empty(), "{deleted:?}");
}

/// The way out names a command that works, and that shows the answer.
#[test]
fn a_dataset_with_no_org_units_names_the_command_that_shows_the_answer() {
    let sandbox = Sandbox::new();
    let port = importing_nothing_chap_core_server();
    sandbox
        .init(&[
            "--models",
            "chapkit_ewars_model",
            "--api-port",
            &port.to_string(),
        ])
        .assert()
        .success();
    let dir = sandbox.project();
    let args = ["models", "test", "chapkit_ewars_model", "--backtest", "-d"];
    chap_in(&sandbox, &dir, &args[..4])
        .assert()
        .failure()
        .stdout(predicates::str::contains(format!(
            "run `chap-devops {}` to see the answer",
            args.join(" ")
        )));
    chap_in(&sandbox, &dir, &args)
        .assert()
        .failure()
        .stderr(predicates::str::contains(r#""importedCount":0"#));
}

/// `chapkit test` that stops before its summary has a `[FAILED]` line, and
/// that is the reason.
#[cfg(unix)]
#[test]
fn a_config_that_the_model_refuses_is_the_reason_in_the_row() {
    let sandbox = Sandbox::new();
    let (dir, _) = crate::models_test::tested_project(&sandbox);
    let (fake, _) = crate::models_test::fake_docker(
        "  [FAILED] Failed to create config: {\"title\":\"Validation Error\",\"status\":422,\
         \"errors\":[{\"loc\":[\"region\"],\"msg\":\"String should match pattern\"}]}\n",
        1,
    );
    chap_with_docker(
        &sandbox,
        &dir,
        &fake.path().join("bin"),
        &["models", "test", "chapkit_ewars_model"],
    )
    .assert()
    .failure()
    .stdout(predicates::str::contains(
        "config: `region`: String should match pattern",
    ));
}
