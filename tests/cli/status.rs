use crate::common::*;
use assert_cmd::Command;
use predicates::prelude::PredicateBooleanExt;
use serde_json::Value as Json;
use std::path::Path;

/// Rewrite CRLF line endings as LF, for text that came out of the checkout
/// rather than out of the CLI: the CLI writes `\n` on every platform, and
/// git may not have.
fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// A server that answers every request with an HTML 200, on a port of its own.
///
/// Stands in for whatever else may hold chap-core's port: a dev server, a
/// proxy, a static site.
fn html_server() -> u16 {
    server(
        "text/html; charset=utf-8",
        "<!doctype html><html><body>a dev server</body></html>",
    )
}

#[test]
fn status_does_not_call_something_that_is_not_chap_core_up() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox
        .init(&["--models", "chapkit_ewars_model"])
        .assert()
        .success();

    let url = format!("http://127.0.0.1:{}", html_server());
    let mut status = sandbox.chap();
    status
        .arg("-C")
        .arg(&dir)
        .args(["status", "--url"])
        .arg(&url);
    let assert = status.assert().failure();
    let out = assert.get_output();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);

    // A 200 is not enough: the report says down, and the one error line says
    // what answered instead.
    assert!(
        stdout.contains(&format!("chap-core   down   {url}")),
        "{stdout}"
    );
    assert!(stderr.contains("not chap-core"), "{stderr}");
    assert!(stderr.contains("text/html"), "{stderr}");
    assert!(!stdout.contains("   up   "), "{stdout}");

    // And --json stays one document, with the same verdict in it.
    let (_fake, bin) = docker_running_services(&[]);
    let args = ["--json", "status", "--url", url.as_str()];
    let mut status = chap_with_docker(&sandbox, &dir, &bin, &args);
    let out = status.assert().failure().get_output().stdout.clone();
    let report: Json = serde_json::from_slice(&out).expect("status --json is one document");
    assert_eq!(report["api"]["state"], "down");
    assert!(
        report["api"]["error"]
            .as_str()
            .unwrap()
            .contains("not chap-core")
    );
    assert_eq!(report["models"][0]["state"], "not-running");
    assert_eq!(report["models"][0]["reach"], "internal");
    assert_eq!(report["version"]["pinned"], true);
}

/// A chap-core that answers 401 is up and refusing the token, not down: the
/// row says so, the registry it could not read is not guessed at, and the one
/// error line is about the token rather than the container. `/health` is open
/// on a real chap-core, so the 401 comes from the registry.
#[test]
fn status_calls_a_refused_token_a_refused_token_and_not_down() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    let port = protected_chap_core_server();
    sandbox
        .init(&[
            "--models",
            "chapkit_ewars_model",
            "--api-port",
            &port.to_string(),
        ])
        .assert()
        .success();
    let url = format!("http://127.0.0.1:{port}");

    let out = chap_in(&sandbox, &dir, &["status", "--url", &url])
        .env_remove("CHAP_API_TOKEN")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stdout.contains(&format!("chap-core   up, token rejected   {url}")),
        "{stdout}"
    );
    assert!(!stdout.contains("down"), "{stdout}");
    // No model table: every row would claim a registration it could not see.
    assert!(!stdout.contains("not registered"), "{stdout}");
    assert!(
        stderr.contains("is up and did not accept the API token"),
        "{stderr}"
    );
    assert!(
        stderr.contains("answers /v2/services with HTTP 401"),
        "{stderr}"
    );
    assert!(!stderr.contains("something in front of"), "{stderr}");
    assert!(!stderr.contains("not responding"), "{stderr}");

    let out = chap_in(&sandbox, &dir, &["--json", "status", "--url", &url])
        .env_remove("CHAP_API_TOKEN")
        .assert()
        .failure()
        .get_output()
        .stdout
        .clone();
    let report: Json = serde_json::from_slice(&out).expect("status --json is one document");
    assert_eq!(report["api"]["state"], "rejected");
}

/// The API token belongs to this deployment, so a `--url` that is another
/// server does not get it. The deployment's own address does.
#[test]
fn status_sends_the_token_to_this_deployment_only() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    let (own, own_seen) = Hub::new().start_seen();
    let (other, other_seen) = Hub::new().start_seen();
    sandbox
        .init(&["--models", "none", "--api-port", &own.to_string()])
        .assert()
        .success();
    sandbox.auth(&["enable"]).assert().success();
    let token = env_value(&sandbox.env(), "CHAP_API_TOKEN")
        .expect("a token in `.env`")
        .to_string();

    for (port, seen, wanted) in [
        (own, own_seen, Some(format!("Bearer {token}"))),
        (other, other_seen, None),
    ] {
        let url = format!("http://127.0.0.1:{port}");
        chap_in(&sandbox, &dir, &["status", "--url", &url])
            .env_remove("CHAP_API_TOKEN")
            .output()
            .expect("chap-devops runs");
        let seen = seen.lock().expect("the request log");
        assert!(!seen.is_empty(), "nothing asked at {url}");
        for (path, authorization) in seen.iter() {
            assert_eq!(authorization, &wanted, "{url}{path}");
        }
    }
}

/// The version on the chap-core line is the one the running build reports on
/// `/system/info`, with its revision, and not the tag the project pins.
#[test]
fn status_reports_the_version_chap_core_runs() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    let port = chap_core_server();
    sandbox
        .init(&["--api-port", &port.to_string()])
        .assert()
        .success();
    let url = format!("http://127.0.0.1:{port}");

    let out = chap_in(&sandbox, &dir, &["--json", "status", "--url", &url])
        .output()
        .expect("chap-devops runs")
        .stdout;
    let report: Json = serde_json::from_slice(&out).expect("status --json is one document");
    assert_eq!(report["api"]["state"], "up", "{report}");
    assert_eq!(report["version"]["value"], CHAP_CORE_VERSION);
    assert_eq!(report["version"]["pinned"], false);
    assert_eq!(report["version"]["revision"], CHAP_CORE_REVISION);
}

#[test]
fn the_wrappers_speak_up_for_a_project_that_was_never_started() {
    if !docker_ready() {
        return;
    }
    let sandbox = Sandbox::new();
    // A directory of its own: compose names the project after it, and these
    // wrappers ask docker about that name.
    let dir = sandbox.home.path().join("chap-devops-never-started");
    // An API port of this test's own: `status` below has to find nothing
    // answering for "Chap is not running" to be the truth about it, and the
    // default 8000 is a port a developer may well be serving something on.
    let api_port = free_port();
    let mut init = sandbox.chap();
    init.arg("init")
        .arg(&dir)
        .args(["--models", "chapkit_ewars_model", "--api-port"])
        .arg(api_port.to_string());
    init.assert().success();

    // `docker compose logs` on a project with no containers prints nothing at
    // all and exits 0; the wrapper says what is going on, and fails.
    chap_in(&sandbox, &dir, &["logs"])
        .assert()
        .failure()
        .stdout(predicates::str::contains(
            "nothing is running for this deployment; start it with `chap-devops up`",
        ));

    // The same line for `docker ps`, which is a question, not a failure.
    chap_in(&sandbox, &dir, &["docker", "ps"])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "nothing is running for this deployment",
        ));

    // Under --json the answer is still one document: an empty list.
    let out = chap_in(&sandbox, &dir, &["--json", "docker", "ps"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let value: Json = serde_json::from_slice(&out).expect("docker ps --json is one document");
    assert_eq!(value, serde_json::json!([]));

    // `down` says what it stopped, even when that was nothing.
    chap_in(&sandbox, &dir, &["down"])
        .assert()
        .success()
        .stdout(predicates::str::contains("nothing was running"));

    // `status` on a deployment that was never started is one line about the
    // stack, not a table of models that cannot have registered.
    chap_in(&sandbox, &dir, &["status"])
        .assert()
        .failure()
        .stdout(predicates::str::contains(
            "Chap is not running; start it with `chap-devops up`",
        ));
}

#[test]
fn up_offers_both_names_for_running_in_the_foreground() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--models", "none"]).assert().success();

    chap_in(&sandbox, &dir, &["up", "--help"])
        .assert()
        .success()
        .stdout(predicates::str::contains("-a, --attach"))
        .stdout(predicates::str::contains("[alias: --foreground]"))
        .stdout(predicates::str::contains(
            "Run in the foreground and stream all logs (Ctrl-C stops Chap)",
        ));
}

#[test]
fn the_command_reference_chapter_matches_the_help_texts() {
    // `docs-markdown` needs neither a project nor the network, so it runs
    // straight out of the repository.
    let out = Command::cargo_bin("chap-devops")
        .expect("the chap-devops binary is built")
        .arg("docs-markdown")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let generated = String::from_utf8(out).expect("the reference is UTF-8");

    // Read through whatever the checkout did to it: a Windows clone with
    // git's default `core.autocrlf` has CRLF on disk, and `--help` is
    // rendered with `\n` everywhere.
    let committed = normalize_newlines(&read(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/reference.md"),
    ));

    assert_eq!(
        generated, committed,
        "docs/reference.md no longer matches the `--help` texts; \
         run `make docs-reference` and commit the result"
    );
}

#[test]
fn init_without_the_flag_leaves_both_secrets_commented() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox
        .init(&["--models", "chapkit_ewars_model"])
        .assert()
        .success()
        .stdout(predicates::str::contains("API token:").not());

    let env = sandbox.env();
    assert!(env.contains("\n# CHAP_API_TOKEN=\n"), "{env}");
    assert!(env.contains("\n# SERVICEKIT_REGISTRATION_KEY=\n"), "{env}");
    assert_eq!(env_value(&env, "CHAP_API_TOKEN"), None);
    assert_eq!(env_value(&env, "SERVICEKIT_REGISTRATION_KEY"), None);

    // Nothing is protected, and the overlay ships the line commented out, the
    // way chap-core's own example does.
    let state = state(&dir);
    assert_eq!(state["auth"]["api_token"], false);
    assert_eq!(state["auth"]["registration_key"], false);
    assert!(!overlay_sends_the_key(&dir));
    assert!(
        read(&dir.join("compose.chapkit-ewars-model.yml"))
            .contains("      # SERVICEKIT_REGISTRATION_KEY:")
    );
}

/// A chap-core elsewhere runs no image this deployment pins: the line shows
/// only the version it reports, and a chap-core that does not answer gets a
/// way out that names no `chap` service.
#[test]
fn status_of_a_chap_core_elsewhere_shows_no_pin_and_no_chap_service() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    let url = format!("http://127.0.0.1:{}", free_port());
    sandbox
        .init(&["--models", "none", "--chap-core-url", &url])
        .assert()
        .success();

    let out = chap_in(&sandbox, &dir, &["status", "--url", &url])
        .assert()
        .failure()
        .get_output()
        .clone();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stdout.contains("pinned"), "{stdout}");
    assert!(!stdout.contains("latest"), "{stdout}");
    assert!(!stderr.contains("chap-devops logs"), "{stderr}");
    assert!(
        stderr.contains("this deployment does not run it, so start it there"),
        "{stderr}"
    );

    let port = chap_core_server();
    let url = format!("http://127.0.0.1:{port}");
    chap_in(
        &sandbox,
        &dir,
        &["components", "enable", "chap-core", "--url", &url],
    )
    .assert()
    .success();
    let out = chap_in(&sandbox, &dir, &["status", "--url", &url])
        .output()
        .expect("chap-devops runs")
        .stdout;
    let stdout = String::from_utf8_lossy(&out);
    let line = stdout
        .lines()
        .find(|line| line.starts_with("chap-core"))
        .expect("a chap-core line");
    assert!(line.contains(CHAP_CORE_VERSION), "{line}");
    assert!(!line.contains("latest"), "{line}");
}

/// Without chap-core, no model registers, so `--json` names no model as
/// missing: a script that reads `missing` sees no false failure.
#[test]
fn status_without_chap_core_names_no_model_as_missing() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox
        .init(&["--only", "none", "--models", "chapkit_ewars_model"])
        .assert()
        .success();
    let report = json_of(
        chap_in(&sandbox, &dir, &["--json", "status"])
            .arg("--timeout")
            .arg("1"),
    );
    assert_eq!(report["missing"], serde_json::json!([]), "{report}");
    assert_eq!(report["models"][0]["id"], "chapkit-ewars-model", "{report}");
}

/// A DHIS2 whose image does not know the migrations of its database never
/// starts, so `status` names the cause and not `starting`.
#[cfg(unix)]
#[test]
fn status_names_a_dhis2_image_that_is_older_than_the_database() {
    use std::os::unix::fs::PermissionsExt;
    let sandbox = Sandbox::new();
    sandbox
        .init(&["--only", "dhis2", "--dhis2-port", "18797"])
        .assert()
        .success();
    let fake = tempfile::tempdir().expect("a directory for the fake docker");
    let docker = fake.path().join("docker");
    std::fs::write(
        &docker,
        "#!/bin/sh\n\
         case \"$*\" in\n\
         *' ps '*) echo '{\"Service\":\"dhis2\",\"State\":\"running\"}';;\n\
         *' logs '*) echo 'Detected applied migration not resolved locally: 2.42.52.';;\n\
         esac\n",
    )
    .expect("the fake docker");
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755))
        .expect("an executable fake docker");

    let out = chap_with_docker(&sandbox, &sandbox.project(), fake.path(), &["status"])
        .assert()
        .failure()
        .get_output()
        .clone();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stdout.contains("unhealthy"), "{stdout}");
    assert!(!stdout.contains("starting"), "{stdout}");
    assert!(
        stderr.contains("older than the database") && stderr.contains("`chap-devops up --pull`"),
        "{stderr}"
    );
}

/// A reader that went away is not an error: `chap-devops models list | head -1`.
#[cfg(unix)]
#[test]
fn a_closed_pipe_is_not_an_error() {
    let sandbox = Sandbox::new();
    sandbox.init(&["--models", "none"]).assert().success();
    for args in [
        &["models", "list"][..],
        &["components", "list"],
        &["auth", "show"],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let mut listing = std::process::Command::new(env!("CARGO_BIN_EXE_chap-devops"));
        let out = listing
            .args(["-C", &sandbox.project().display().to_string(), "--offline"])
            .args(args)
            .env("CHAP_DEVOPS_CACHE_DIR", sandbox.cache.path())
            .env("CHAP_DEVOPS_NO_DOCKER_PROBE", "1")
            .stdout(writer)
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
            .wait_with_output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {said}");
        assert!(!said.contains("pipe"), "{args:?}: {said}");
    }
}
