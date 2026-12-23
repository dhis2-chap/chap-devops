//! `chap-devops cleanup`: deleting what deployments whose directory is gone left in
//! docker, and nothing else. Unix only: the stand-in docker is a shell script.

#![cfg(unix)]

use crate::common::*;
use serde_json::Value as Json;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// A `docker` in which every compose project has two volumes, one free and
/// one a container still mounts until the file `released` is there, and a
/// network, and a project whose directory is called `running` still has a
/// container; it writes each call to `calls.log`.
fn docker_with_leftovers() -> (TempDir, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().expect("a directory for the fake docker");
    let bin = temp.path().join("bin");
    std::fs::create_dir_all(&bin).expect("a bin directory");
    let log = temp.path().join("calls.log");
    // What `network rm` and `volume rm` took, one empty file each.
    let gone = temp.path().join("removed");
    std::fs::create_dir_all(&gone).expect("a directory for removed names");
    let script = format!(
        "#!/bin/sh\n\
         echo \"$*\" >> '{log}'\n\
         case \"$*\" in\n\
         'ps -a -q --filter volume='*_busy_data) test -e '{released}' || echo 0123456789ab; exit 0;;\n\
         'ps -a -q --filter label=com.docker.compose.project=running-'*) echo 0123456789ab; exit 0;;\n\
         'ps -a -q --filter '*) exit 0;;\n\
         'network rm '*) touch \"{gone}/$3\"; exit 0;;\n\
         'network inspect '*) test ! -e \"{gone}/$3\"; exit $?;;\n\
         'volume rm '*) touch \"{gone}/$3\"; exit 0;;\n\
         'volume ls --filter label=com.docker.compose.project='*) \
         p=\"${{4#label=com.docker.compose.project=}}\"; \
         for v in \"${{p}}_ck_model_data\" \"${{p}}_busy_data\"; do \
         test -e \"{gone}/$v\" || echo \"$v\"; done; exit 0;;\n\
         esac\n\
         exit 0\n",
        log = log.display(),
        gone = gone.display(),
        released = temp.path().join("released").display()
    );
    let docker = bin.join("docker");
    std::fs::write(&docker, script).expect("the fake docker");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755))
            .expect("an executable fake docker");
    }
    (temp, bin, log)
}

/// Two deployments chap-devops wrote, `kept` and `gone`, with `gone`'s directory
/// deleted afterwards. Returns their compose project names.
fn one_kept_one_gone(sandbox: &Sandbox) -> (String, String) {
    let mut names = Vec::new();
    for dir in ["kept", "gone"] {
        let dir = sandbox.home.path().join(dir);
        sandbox
            .chap()
            .args(["init"])
            .arg(&dir)
            .args(["--only", "none", "--models", "none"])
            .assert()
            .success();
        names.push(state(&dir)["compose_project"].as_str().unwrap().to_string());
    }
    std::fs::remove_dir_all(sandbox.home.path().join("gone")).unwrap();
    (names[0].clone(), names[1].clone())
}

fn record(sandbox: &Sandbox) -> String {
    read(&sandbox.cache.path().join("data").join("deployments.yaml"))
}

fn json(sandbox: &Sandbox, bin: &Path, args: &[&str]) -> Json {
    let mut argv = vec!["--json"];
    argv.extend_from_slice(args);
    let out = chap_with_docker(sandbox, sandbox.home.path(), bin, &argv)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    serde_json::from_slice(&out).expect("one JSON document")
}

#[test]
fn init_records_the_deployment_for_cleanup() {
    let sandbox = Sandbox::new();
    let (kept, gone) = one_kept_one_gone(&sandbox);
    let record = record(&sandbox);
    assert!(record.contains(&format!("{kept}:")), "{record}");
    assert!(record.contains(&format!("{gone}:")), "{record}");
}

#[test]
fn a_dry_run_lists_the_gone_deployments_free_volumes_and_deletes_nothing() {
    let sandbox = Sandbox::new();
    let (kept, gone) = one_kept_one_gone(&sandbox);
    let (_fake, bin, log) = docker_with_leftovers();

    let doc = json(&sandbox, &bin, &["cleanup", "--dry-run"]);
    assert_eq!(doc["present"], 1, "{doc}");
    let leftovers = doc["leftovers"].as_array().unwrap();
    assert_eq!(leftovers.len(), 1, "{doc}");
    assert_eq!(leftovers[0]["project"], gone.as_str());
    // The volume a container mounts is not offered.
    assert_eq!(
        leftovers[0]["volumes"],
        serde_json::json!([format!("{gone}_ck_model_data")])
    );
    assert_eq!(leftovers[0]["network"], format!("{gone}_default"));
    // It is named with the container that holds it, and the evidence for
    // "removed" is there to read before anything goes.
    assert_eq!(
        doc["kept"][0]["reason"],
        format!(
            "a container still uses {gone}_busy_data; `docker ps -a --filter \
             volume={gone}_busy_data` shows it"
        ),
        "{doc}"
    );
    let evidence = leftovers[0]["evidence"].as_str().unwrap();
    assert!(evidence.starts_with("the directory is missing, and "));
    let text = chap_with_docker(
        &sandbox,
        sandbox.home.path(),
        &bin,
        &["cleanup", "--dry-run"],
    )
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
    let text = String::from_utf8(text).unwrap();
    assert!(text.contains(&format!("): {evidence}\n")), "{text}");
    assert!(
        text.contains("if you moved one of these deployments, run `chap-devops sync` in its new"),
        "{text}"
    );

    let calls = read(&log);
    assert!(!calls.contains("volume rm"), "{calls}");
    // The deployment that still exists is listed, and nothing more.
    assert!(
        calls
            .lines()
            .filter(|call| call.contains(&kept))
            .all(|call| call.starts_with("volume ls ")),
        "{calls}"
    );
    assert_eq!(doc["in_place"][0]["project"], kept.as_str(), "{doc}");
}

#[test]
fn under_json_cleanup_refuses_to_delete_without_yes() {
    let sandbox = Sandbox::new();
    one_kept_one_gone(&sandbox);
    let (_fake, bin, log) = docker_with_leftovers();
    let out = chap_with_docker(&sandbox, sandbox.home.path(), &bin, &["--json", "cleanup"])
        .assert()
        .failure()
        .get_output()
        .stdout
        .clone();
    let doc: Json = serde_json::from_slice(&out).expect("one JSON document");
    assert!(
        doc["hint"]
            .as_str()
            .unwrap()
            .contains("`chap-devops cleanup --yes`"),
        "{doc}"
    );
    assert!(!read(&log).contains("volume rm"));
}

/// A docker that answers some questions and not others proves nothing: no
/// volume goes, and the deployment stays in the record.
#[test]
fn cleanup_stops_when_docker_does_not_answer_about_the_volumes() {
    for silent in [
        "'volume ls '*",
        "'ps -a -q --filter volume='*",
        "'ps -a -q --filter label='*",
    ] {
        let sandbox = Sandbox::new();
        let (_, gone) = one_kept_one_gone(&sandbox);
        let (_fake, bin, log) = docker_with_leftovers();
        let docker = bin.join("docker");
        let script = read(&docker).replacen(
            "case \"$*\" in\n",
            &format!("case \"$*\" in\n{silent}) exit 1;;\n"),
            1,
        );
        std::fs::write(&docker, script).unwrap();
        chap_with_docker(&sandbox, sandbox.home.path(), &bin, &["cleanup", "--yes"])
            .assert()
            .failure()
            .stderr(predicates::str::contains("docker is not answering"));
        assert!(!read(&log).contains(" rm "), "{silent}");
        assert!(record(&sandbox).contains(&gone), "{silent}");
    }
}

/// A deployment moved while it was down keeps its data, with the command
/// that records its new directory.
#[test]
fn cleanup_keeps_a_deployment_that_was_moved() {
    let sandbox = Sandbox::new();
    let (_, gone) = one_kept_one_gone(&sandbox);
    let moved = sandbox.home.path().join("moved");
    std::fs::create_dir_all(moved.join(".chap-devops")).unwrap();
    std::fs::write(
        moved.join(".chap-devops").join("project.yaml"),
        format!("compose_project: {gone}\n"),
    )
    .unwrap();
    let (_fake, bin, log) = docker_with_leftovers();
    let doc = json(&sandbox, &bin, &["cleanup", "--yes"]);
    assert_eq!(doc["leftovers"], serde_json::json!([]), "{doc}");
    assert_eq!(doc["kept"][0]["project"], gone.as_str(), "{doc}");
    let reason = doc["kept"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("moved sync`"), "{reason}");
    assert!(!read(&log).contains("volume rm"));
    assert!(record(&sandbox).contains(&gone));
}

#[test]
fn cleanup_yes_deletes_the_leftovers_and_forgets_the_deployment() {
    let sandbox = Sandbox::new();
    let (kept, gone) = one_kept_one_gone(&sandbox);
    let (fake, bin, log) = docker_with_leftovers();

    let doc = json(&sandbox, &bin, &["cleanup", "--yes"]);
    assert_eq!(
        doc["removed_volumes"],
        serde_json::json!([format!("{gone}_ck_model_data")]),
        "{doc}"
    );
    assert_eq!(
        doc["removed_networks"],
        serde_json::json!([format!("{gone}_default")])
    );
    let calls = read(&log);
    assert!(
        calls
            .lines()
            .any(|l| l == format!("volume rm {gone}_ck_model_data")),
        "{calls}"
    );
    assert!(
        !calls
            .lines()
            .any(|l| l == format!("volume rm {gone}_busy_data")),
        "a volume a container mounts stays: {calls}"
    );

    assert!(
        !calls
            .lines()
            .any(|l| l.contains(" rm ") && l.contains(&kept)),
        "nothing of a deployment that still exists goes: {calls}"
    );

    // The deployment stays in the record while one of its volumes is held, so
    // the run after the container is gone finds the volume.
    assert!(record(&sandbox).contains(&gone));
    std::fs::write(fake.path().join("released"), "").unwrap();
    let doc = json(&sandbox, &bin, &["cleanup", "--yes"]);
    assert_eq!(
        doc["removed_volumes"],
        serde_json::json!([format!("{gone}_busy_data")]),
        "{doc}"
    );
    let record = record(&sandbox);
    assert!(!record.contains(&gone), "{record}");
    assert!(record.contains(&kept), "{record}");

    // A third run has nothing left to do, and says so in one line; the
    // count of deployments still in place is a hint.
    let stdout = |args: &[&str]| {
        String::from_utf8(
            chap_with_docker(&sandbox, sandbox.home.path(), &bin, args)
                .assert()
                .success()
                .get_output()
                .stdout
                .clone(),
        )
        .unwrap()
    };
    // The volumes of a deployment that still exists stay, and the line names
    // the command that deletes them.
    let kept_line = "kept 2 volumes of 1 deployment that still exists; to delete the data of a \
                     deployment, run `chap-devops down --volumes` in its directory\n";
    assert_eq!(
        stdout(&["cleanup"]),
        format!("nothing to clean up\n{kept_line}")
    );
    assert_eq!(
        stdout(&["-v", "cleanup"]),
        format!(
            "nothing to clean up\n{kept_line}\
             hint: {kept} ({}): {kept}_ck_model_data, {kept}_busy_data\n\
             hint: 1 recorded deployment is still in place\n",
            sandbox.home.path().join("kept").display()
        )
    );
}

/// A removed deployment that still has a container is not cleaned up: its
/// volumes may be in use, and the line names the command that stops it.
#[test]
fn a_removed_deployment_with_containers_is_kept_and_says_how_to_stop_them() {
    let sandbox = Sandbox::new();
    let dir = sandbox.home.path().join("running");
    sandbox
        .chap()
        .args(["init"])
        .arg(&dir)
        .args(["--only", "none", "--models", "none"])
        .assert()
        .success();
    let name = state(&dir)["compose_project"].as_str().unwrap().to_string();
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::write(sandbox.home.path().join("notes.txt"), "").unwrap();
    let (_fake, bin, log) = docker_with_leftovers();

    let doc = json(&sandbox, &bin, &["cleanup", "--yes"]);
    assert_eq!(doc["leftovers"], serde_json::json!([]), "{doc}");
    assert_eq!(doc["kept"][0]["project"], name.as_str());
    assert!(
        doc["kept"][0]["reason"]
            .as_str()
            .unwrap()
            .contains(&format!("`docker compose -p {name} down`")),
        "{doc}"
    );
    assert!(!read(&log).contains("volume rm"));
}

/// A deployment deleted with a whole tree, such as a temporary directory, is
/// cleaned up: the nearest directory that remains still holds other files. Two
/// below an empty directory, like a mount point with no disk, are kept, and
/// they make one warning; `-v` names each one.
#[test]
fn a_deleted_tree_is_cleaned_up_and_possible_unmounted_disks_make_one_warning() {
    let sandbox = Sandbox::new();
    let (kept, _) = one_kept_one_gone(&sandbox);
    let mut names = Vec::new();
    for (name, dir) in [
        ("tree", "session/scratchpad/tree"),
        ("disk-a", "mountpoint/deploy-a/disk-a"),
        ("disk-b", "mountpoint/deploy-b/disk-b"),
    ] {
        let dir = sandbox.home.path().join(dir);
        sandbox
            .chap()
            .args(["init"])
            .arg(&dir)
            .args(["--only", "none", "--models", "none"])
            .assert()
            .success();
        names.push((
            name,
            state(&dir)["compose_project"].as_str().unwrap().to_string(),
        ));
    }
    std::fs::remove_dir_all(sandbox.home.path().join("session")).unwrap();
    std::fs::remove_dir_all(sandbox.home.path().join("mountpoint")).unwrap();
    std::fs::create_dir(sandbox.home.path().join("mountpoint")).unwrap();
    let (_fake, bin, _log) = docker_with_leftovers();

    let doc = json(&sandbox, &bin, &["cleanup", "--dry-run"]);
    let gone: Vec<&str> = doc["leftovers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|l| l["project"].as_str())
        .collect();
    assert!(gone.contains(&names[0].1.as_str()), "{doc}");
    let unmounted = names[1..].iter().filter(|(_, name)| {
        let kept = doc["kept"].as_array().unwrap();
        kept.iter().any(|k| k["project"] == name.as_str())
    });
    assert_eq!(unmounted.count(), 2, "{doc}");
    for list in ["leftovers", "kept", "forgotten"] {
        assert!(!doc[list].to_string().contains(&kept), "{list}: {doc}");
    }

    let out = chap_with_docker(
        &sandbox,
        sandbox.home.path(),
        &bin,
        &["cleanup", "--dry-run"],
    )
    .assert()
    .success()
    .get_output()
    .clone();
    let stderr = String::from_utf8(out.stderr).unwrap();
    let warnings: Vec<&str> = stderr
        .lines()
        .filter(|l| l.starts_with("warning:") && !l.contains("a container still uses"))
        .collect();
    assert_eq!(
        warnings,
        [
            "warning: kept 2 deployments whose directory is missing, as on a disk that is not \
             mounted; mount it, or see `chap-devops cleanup -v` for the list"
        ],
        "{stderr}"
    );

    let verbose = chap_with_docker(
        &sandbox,
        sandbox.home.path(),
        &bin,
        &["-v", "cleanup", "--dry-run"],
    )
    .assert()
    .success()
    .get_output()
    .clone();
    let text = String::from_utf8_lossy(&verbose.stdout).to_string()
        + &String::from_utf8_lossy(&verbose.stderr);
    for (_, name) in &names[1..] {
        assert!(text.contains(&format!("hint: kept {name} (was ")), "{text}");
    }
}
