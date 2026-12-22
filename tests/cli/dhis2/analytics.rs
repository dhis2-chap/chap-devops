//! How an analytics run ends: the steps DHIS2 skips, a run that fails, and a
//! run that leaves no success behind.

use super::*;

/// One notification of an analytics run, `at` seconds into it.
#[cfg(unix)]
fn note(at: u32, level: &str, message: &str, completed: bool) -> Json {
    serde_json::json!({
        "time": format!("2026-09-25T10:00:{at:02}.000"),
        "level": level, "message": message, "completed": completed,
    })
}

/// DHIS2 sends an `ERROR` for a step that it skips, and the run goes on. So
/// the run succeeded, with a warning about the step.
#[cfg(unix)]
#[test]
fn dhis2_analytics_does_not_fail_on_a_step_that_dhis2_skipped() {
    let stand_in = Dhis2StandIn::with(Dhis2State {
        inherited_analytics: true,
        analytics_job: Some(serde_json::json!([
            note(1, "INFO", "Creating 5 indexes", false),
            note(2, "ERROR", "could not create index in_x", false),
            note(9, "INFO", "Analytics tables updated", true),
        ])),
        ..Dhis2State::default()
    });
    let (sandbox, dir, _temp, bin) = dhis2_connected(&stand_in);

    dhis2_chap(&sandbox, &dir, &bin, None, &["analytics"])
        .assert()
        .success()
        .stdout(predicates::str::contains("analytics finished in"))
        .stderr(predicates::str::contains(
            "warning: DHIS2 skipped 1 step that failed: could not create index in_x; \
             `chap-devops logs dhis2` has the rest",
        ));
}

/// When a step stops the run, DHIS2 does not say that the run failed: it
/// answers `completed` and records no new success.
#[cfg(unix)]
#[test]
fn dhis2_analytics_fails_when_a_failed_step_left_no_success() {
    let stand_in = Dhis2StandIn::with(Dhis2State {
        inherited_analytics: true,
        analytics_unrecorded: true,
        analytics_job: Some(serde_json::json!([
            note(2, "ERROR", "no space left on device", false),
            note(3, "INFO", "parallel processing aborted", true),
        ])),
        ..Dhis2State::default()
    });
    let (sandbox, dir, _temp, bin) = dhis2_connected(&stand_in);

    dhis2_chap(&sandbox, &dir, &bin, None, &["analytics"])
        .assert()
        .failure()
        .stderr(predicates::str::contains("the analytics run failed after"))
        .stderr(predicates::str::contains("no space left on device"));
}

/// A cancelled run ends as `completed` with no error. The success that DHIS2
/// records did not move, so the run is not called finished.
#[cfg(unix)]
#[test]
fn dhis2_analytics_does_not_call_a_run_with_no_new_success_finished() {
    let cancelled = || {
        Dhis2StandIn::with(Dhis2State {
            inherited_analytics: true,
            analytics_unrecorded: true,
            analytics_job: Some(serde_json::json!([note(
                3,
                "INFO",
                "Populating analytics_2024",
                true
            )])),
            ..Dhis2State::default()
        })
    };
    let stand_in = cancelled();
    let (sandbox, dir, _temp, bin) = dhis2_connected(&stand_in);
    dhis2_chap(&sandbox, &dir, &bin, None, &["analytics"])
        .assert()
        .success()
        .stdout(predicates::str::contains("the analytics run ended after"))
        .stdout(predicates::str::contains("analytics finished").not())
        .stderr(predicates::str::contains(
            "warning: DHIS2 recorded no new analytics success, so the run may have been cancelled",
        ));

    let stand_in = cancelled();
    let (sandbox, dir, _temp, bin) = dhis2_connected(&stand_in);
    let hub = Some(stand_in.port);
    let report = json_of(&mut dhis2_chap(
        &sandbox,
        &dir,
        &bin,
        hub,
        &["connect", "--json"],
    ));
    assert_eq!(report["analytics"]["finished"], false, "{report}");
    assert!(
        report["next"]
            .as_str()
            .is_some_and(|next| next.contains("still missing")),
        "{report}"
    );
}

/// Analytics is the last step. When it fails, the route and the apps are in
/// place, so they are reported and recorded, and the exit code is a failure.
#[cfg(unix)]
#[test]
fn dhis2_connect_reports_and_records_what_it_did_before_analytics_failed() {
    let failing = || {
        Dhis2StandIn::with(Dhis2State {
            analytics_job: Some(serde_json::json!([note(2, "ERROR", "out of disk", true)])),
            ..Dhis2State::default()
        })
    };
    let connected_at = |dir: &std::path::Path| {
        let text = std::fs::read_to_string(dir.join(".chap-devops").join("components.yaml"));
        text.unwrap().contains("connected_at:")
    };

    let stand_in = failing();
    let (sandbox, dir, _temp, bin) = dhis2_connected(&stand_in);
    dhis2_chap(&sandbox, &dir, &bin, Some(stand_in.port), &["connect"])
        .assert()
        .failure()
        .stdout(predicates::str::contains("created the `chap` route"))
        .stdout(predicates::str::contains("installed Modeling App 7.1.0"))
        .stdout(predicates::str::contains("can reach Chap").not())
        .stderr(predicates::str::contains("the analytics run failed after"))
        .stderr(predicates::str::contains("out of disk"));
    assert!(connected_at(&dir), "the route and the apps are recorded");

    // Under `--json` that is one document, with the reason in it.
    let stand_in = failing();
    let (sandbox, dir, _temp, bin) = dhis2_connected(&stand_in);
    let hub = Some(stand_in.port);
    let mut connect = dhis2_chap(&sandbox, &dir, &bin, hub, &["connect", "--json"]);
    let report = json_of(&mut connect);
    assert_eq!(report["route"]["verified"], true, "{report}");
    assert_eq!(report["record"], "recorded", "{report}");
    assert!(report["analytics"].is_null(), "{report}");
    assert!(
        report["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|line| line["level"] == "warning"
                && line["text"]
                    .as_str()
                    .is_some_and(|text| text.contains("out of disk"))),
        "{report}"
    );
    connect.assert().failure();
}
