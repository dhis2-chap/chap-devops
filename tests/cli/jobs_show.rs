//! `chap-devops jobs show` and a filter that matches nothing, and a
//! redirect that `chap-devops api` cannot follow.

use crate::common::*;
use serde_json::{Value as Json, json};
use std::path::PathBuf;

/// A job as chap-core v2.6.0 and later sends it, with a field that
/// chap-devops does not know.
fn failed_job() -> Json {
    json!({
        "id": "f293520a-196a-480b-b4e0-67fc9bb67b25", "type": "create_backtest",
        "name": "eval", "status": "FAILURE", "start_time": "2026-09-24T16:34:12.911182",
        "end_time": "2026-09-24T16:34:27.411712", "result": null,
        "error": "ModelFailedException: the model gave no forecast",
        "dataset_id": 41, "model_id": 20, "model_version": "1.0.1",
        "parameters": {"nPeriods": 3}, "created_by": "modeling-app",
        "queue": "celery",
    })
}

fn project_with(sandbox: &Sandbox, list: Json) -> PathBuf {
    let port = answering_chap_core_server(Box::new(move |_, path, _| {
        (path.split('?').next() == Some("/v1/jobs")).then(|| (200, list.to_string()))
    }));
    sandbox
        .init(&["--models", "none", "--api-port", &port.to_string()])
        .assert()
        .success();
    sandbox.project()
}

#[test]
fn jobs_show_gives_the_reason_of_a_failure_and_everything_else_chap_core_sent() {
    let sandbox = Sandbox::new();
    let dir = project_with(&sandbox, json!([failed_job()]));

    chap_in(&sandbox, &dir, &["jobs", "show", "f293520a"])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "ModelFailedException: the model gave no forecast",
        ))
        .stdout(predicates::str::contains("nPeriods=3"))
        .stdout(predicates::str::contains("modeling-app"));

    let value = json_of(&mut chap_in(
        &sandbox,
        &dir,
        &["--json", "jobs", "show", "f293520a"],
    ));
    for (key, sent) in failed_job().as_object().expect("an object") {
        if key != "status" {
            assert_eq!(&value[key], sent, "{key}: {value}");
        }
    }
    assert_eq!(value["duration_seconds"], 15, "{value}");
}

#[test]
fn jobs_with_a_filter_that_matches_nothing_does_not_say_that_there_are_no_jobs() {
    let sandbox = Sandbox::new();
    let dir = project_with(&sandbox, json!([]));
    for args in [
        &["jobs", "--type", "nope"][..],
        &["jobs", "--status", "FAILURE"],
        &["jobs", "--limit", "0"],
    ] {
        chap_in(&sandbox, &dir, args)
            .assert()
            .success()
            .stdout("no job matches the filters\n");
    }
    let value = json_of(&mut chap_in(
        &sandbox,
        &dir,
        &["--json", "jobs", "--status", "FAILURE"],
    ));
    assert_eq!(
        value,
        json!({
            "jobs": [],
            "messages": [{"level": "info", "text": "no job matches the filters"}],
        })
    );
}

#[test]
fn api_gives_the_address_of_a_redirect_that_it_does_not_follow() {
    use std::io::Write;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            read_request(&mut stream);
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 307 Temporary Redirect\r\n\
                     Location: http://127.0.0.1:{port}/v1/rows/\r\n\
                     Content-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            );
        }
    });
    let sandbox = Sandbox::new();
    let url = format!("http://127.0.0.1:{port}");
    chap_in(
        &sandbox,
        sandbox.home.path(),
        &["api", "POST", "/v1/rows", "--data", "{}", "--url", &url],
    )
    .assert()
    .code(1)
    .stderr(predicates::str::contains("307 Temporary Redirect"))
    .stderr(predicates::str::contains(format!(
        "http://127.0.0.1:{port}/v1/rows/"
    )));
}
