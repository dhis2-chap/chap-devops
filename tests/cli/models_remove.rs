//! `chap-devops models remove --purge` for a model that is not enabled: what
//! became of its data volume. Unix only: the stand-in docker is a shell script.

#![cfg(unix)]

use crate::common::*;
use std::path::Path;

const ID: &str = "chapkit_example_manual_model";

/// `models remove ID --purge` of an added model that is off, with `bin` as
/// the whole PATH.
fn purge(bin: &Path) -> assert_cmd::assert::Assert {
    let (sandbox, _dir, port) = added_sandbox(Hub::new());
    sandbox
        .online(port)
        .args(["models", "add", "--yes"])
        .arg("https://github.com/chap-models/chapkit_example_manual_model")
        .assert()
        .success();
    sandbox.models(&["disable", ID]).assert().success();
    sandbox
        .models(&["remove", ID, "--purge", "--keep-in-chap"])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .assert()
        .success()
        .stdout(predicates::str::starts_with(format!("removed {ID}\n")))
}

/// The volume that went is a line of the result, not a hint.
#[test]
fn a_removed_volume_is_reported() {
    let (_fake, bin, _log) = docker_with_leftover_volume(true);
    purge(&bin).stdout(predicates::str::contains(format!("_ck_{ID}_data\n")));
}

/// A volume that did not go needs attention.
#[test]
fn a_refused_volume_is_a_warning() {
    let (_fake, bin, _log) = docker_with_leftover_volume(false);
    purge(&bin)
        .stderr(predicates::str::is_match("warning: volume .* could not be removed: ").unwrap());
}

/// Without a docker CLI nothing was checked, so the line does not say that
/// there is no volume.
#[test]
fn a_missing_docker_is_named() {
    let empty = tempfile::tempdir().expect("an empty directory");
    if ["/usr/bin/docker", "/bin/docker"]
        .iter()
        .any(|docker| Path::new(docker).exists())
    {
        return;
    }
    purge(empty.path()).stderr(predicates::str::contains(
        "could not be removed: `docker` was not found on PATH",
    ));
}

/// An id that the marketplace listed after `models add` took it: `remove` takes
/// only the leftover definition, and the model that runs stays.
#[test]
fn a_leftover_definition_goes_without_the_marketplace_model() {
    const MODEL: &str = "chapkit_ewars_model";
    let sandbox = Sandbox::new();
    sandbox.init(&["--models", MODEL]).assert().success();
    let state = sandbox.project().join(".chap-devops");
    std::fs::write(
        state.join("models-manual.yaml"),
        format!(
            "{MODEL}:\n  service_id: mine\n  display_name: Mine\n  image: ghcr.io/me/mine\n  \
             tag: sha-1111111\n  data_dir: /srv/data\n  user: 1234:1234\n  added: '2026-09-24'\n"
        ),
    )
    .expect("a leftover definition");
    let before = read(&state.join("models.yaml"));

    let info = sandbox
        .models(&["info", MODEL])
        .output()
        .expect("models info");
    let info = String::from_utf8_lossy(&info.stdout).to_string();
    assert!(!info.contains("models add"), "{info}");

    sandbox
        .models(&["remove", MODEL, "--purge"])
        .assert()
        .success()
        .stdout(predicates::str::starts_with(format!(
            "removed the local definition of {MODEL}; the model runs from the marketplace, so it \
             did not change\n"
        )));
    assert_eq!(read(&state.join("models.yaml")), before);
    assert!(!read(&state.join("models-manual.yaml")).contains(MODEL));
}
