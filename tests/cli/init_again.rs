//! `chap-devops init --force` over a deployment that is there: what goes away
//! and what is kept, and what an `init` that writes no `.env` leaves to do.

use crate::common::*;
use predicates::prelude::PredicateBooleanExt;
use serde_json::Value as Json;

/// `.chap-devops/components.yaml` as JSON.
fn components(sandbox: &Sandbox) -> Json {
    let path = sandbox.project().join(".chap-devops/components.yaml");
    serde_json::to_value(yaml(&path)).expect("components.yaml maps to JSON")
}

/// `--only` without chap-core takes chap-core away: it says so, removes the
/// two compose files, and keeps the image pin for when chap-core comes back.
#[test]
fn only_without_chap_core_says_that_chap_core_goes() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox
        .init(&["--with", "s3", "--chap-tag", "v2.4.0"])
        .assert()
        .success();
    assert!(dir.join("compose.yml").is_file());

    let out = sandbox
        .init(&["--force", "--only", "ogs", "--json"])
        .assert()
        .success()
        .stderr(predicates::str::contains(
            "warning: this directory had the chap-core component and this run does not ask for \
             it, so compose.yml and compose.chap-devops.yml are removed and its data volumes are \
             left behind; re-run with `--only ogs,chap-core` to keep it",
        ))
        .stderr(predicates::str::contains(
            "re-run with `--only ogs,s3` to keep it",
        ))
        .get_output()
        .stdout
        .clone();
    let value: Json = serde_json::from_slice(&out).expect("init --json is JSON");
    assert_eq!(
        value["dropped_components"],
        serde_json::json!(["chap-core", "s3"])
    );
    for file in ["compose.yml", "compose.chap-devops.yml", "compose.s3.yml"] {
        assert!(!dir.join(file).exists(), "{file} is left behind");
    }
    assert!(sandbox.env().contains("\nCHAP_IMAGE_TAG=v2.4.0\n"));
    assert_eq!(state(&dir)["chap_image_tag"], "v2.4.0");

    sandbox
        .components(&["enable", "chap-core"])
        .assert()
        .success();
    assert_eq!(state(&dir)["chap_image_tag"], "v2.4.0");
    assert!(dir.join("compose.yml").is_file());

    // `--without chap-core` asks for it, so there is nothing to warn about.
    sandbox
        .init(&["--force", "--without", "chap-core"])
        .assert()
        .success()
        .stderr(predicates::str::contains("had the chap-core component").not());
    assert!(!dir.join("compose.yml").exists());
}

/// A chap-core elsewhere goes with the rest of the old state, so it is named
/// with the option that keeps it.
#[test]
fn an_external_chap_core_that_goes_is_named() {
    let sandbox = Sandbox::new();
    let url = ["--chap-core-url", "http://10.0.0.9:8000"];
    sandbox.init(&url).assert().success();
    sandbox
        .init(&["--force", url[0], url[1]])
        .assert()
        .success()
        .stderr(predicates::str::contains("this directory used").not());
    assert!(!components(&sandbox)["chap-core-external"].is_null());

    sandbox
        .init(&["--force"])
        .assert()
        .success()
        .stderr(predicates::str::contains(
            "warning: this directory used the chap-core at http://10.0.0.9:8000 and this run \
             does not ask for it; re-run with `--chap-core-url http://10.0.0.9:8000` to keep it",
        ));
    assert!(components(&sandbox)["chap-core-external"].is_null());
}

/// `ogs/geoservice.yaml` is the operator's: what the run asked for and the
/// file does not get is a warning, and the record says what the file says.
#[test]
fn the_ogs_options_a_kept_config_does_not_take_are_named() {
    let sandbox = Sandbox::new();
    let config = sandbox.project().join("ogs/geoservice.yaml");
    sandbox.init(&["--only", "ogs"]).assert().success();
    let block = "id: mine\nauthentication:\n  enabled: false\n";
    std::fs::write(&config, block).unwrap();

    sandbox
        .init(&[
            "--force",
            "--only",
            "ogs",
            "--ogs-read-only",
            "--ogs-country",
            "KEN",
        ])
        .assert()
        .success()
        .stderr(predicates::str::contains(
            "warning: ogs/geoservice.yaml is already there, so the --ogs-* values were not used",
        ))
        .stderr(predicates::str::contains(
            "warning: ogs/geoservice.yaml has an authentication value of your own, so \
             chap-devops did not change it; set `enabled: true` in it",
        ));
    assert_eq!(read(&config), block);
    assert_eq!(components(&sandbox)["ogs"]["read_only"], false);

    // Without the option, a file that is read-only stays so, and the record
    // follows it.
    std::fs::write(&config, "id: mine\nauthentication: {enabled: true}\n").unwrap();
    sandbox
        .init(&["--force", "--only", "ogs"])
        .assert()
        .success()
        .stderr(predicates::str::is_empty());
    assert_eq!(components(&sandbox)["ogs"]["read_only"], true);
}

/// `init` reads the port of a kept `.env` as compose does, so it checks and
/// reports the port the API is on, not the one the file overrides.
#[test]
fn a_kept_env_decides_the_port_that_init_checks() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let busy = listener.local_addr().unwrap().port();
    let pinned = free_port();
    let sandbox = Sandbox::new();
    sandbox
        .init(&["--api-port", &pinned.to_string()])
        .assert()
        .success();
    let env = sandbox.env();
    for line in [
        format!("export CHAP_API_PORT={pinned}"),
        format!("CHAP_API_PORT=\"{pinned}\""),
        format!("CHAP_API_PORT={pinned} # mine"),
    ] {
        let body = env.replace(&format!("CHAP_API_PORT={pinned}"), &line);
        std::fs::write(sandbox.project().join(".env"), body).unwrap();
        let out = sandbox
            .init(&["--force", "--api-port", &busy.to_string(), "--json"])
            .assert()
            .success()
            .stderr(predicates::str::contains(format!("port {busy} is already in use")).not())
            .get_output()
            .stdout
            .clone();
        let value: Json = serde_json::from_slice(&out).expect("init --json is JSON");
        assert_eq!(value["api_port"], pinned, "{line}");
        assert_eq!(value["api_url"], format!("http://localhost:{pinned}"));
        assert!(
            value["messages"]
                .to_string()
                .contains(&format!(".env already sets CHAP_API_PORT={pinned}")),
            "{line}: {value}"
        );
    }
}

/// Without a `.env` there is no file for the generated credentials of the
/// store, so the two variables to set are named.
#[test]
fn no_env_names_the_secrets_to_set() {
    let sandbox = Sandbox::new();
    sandbox
        .init(&["--only", "ogs,s3,dhis2", "--no-env"])
        .assert()
        .success()
        .stderr(predicates::str::contains(
            "warning: --no-env wrote no encryption password for dhis2; set \
             DHIS2_ENCRYPTION_PASSWORD in `.env`, with 24 characters or more, before \
             `chap-devops up`",
        ))
        .stderr(predicates::str::contains(
            "warning: --no-env wrote no credentials for s3; set S3_ACCESS_KEY and S3_SECRET_KEY \
             in `.env` before `chap-devops up`",
        ));

    // A `.env` that is there gets them from the sync, as on every run.
    std::fs::write(sandbox.project().join(".env"), "CHAP_API_PORT=18000\n").unwrap();
    sandbox
        .init(&["--force", "--only", "ogs,s3,dhis2", "--no-env"])
        .assert()
        .success()
        .stderr(predicates::str::contains("--no-env wrote no").not());
    assert!(sandbox.env().contains("\nS3_ACCESS_KEY="));
}

/// `--port-base` above the default range leaves a port for every model.
#[test]
fn a_port_base_above_the_default_range_has_room_for_every_model() {
    let sandbox = Sandbox::new();
    let base = 18300;
    sandbox
        .init(&[
            "--only",
            "none",
            "--port-base",
            &base.to_string(),
            "--models",
            "chapkit_ewars_model,auto_arima_chapkit",
        ])
        .assert()
        .success();
    let state = state(&sandbox.project());
    assert_eq!(state["port_range"], serde_json::json!([base, base + 998]));
    let port = |id: &str| state["models"][id]["host_port"].as_u64().expect("a port");
    let (one, two) = (port("chapkit_ewars_model"), port("auto_arima_chapkit"));
    assert!(one != two && one >= base && two >= base, "{one} {two}");
}
