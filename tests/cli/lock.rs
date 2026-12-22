//! Two chap-devops commands on one deployment at once: the state lock in
//! `.chap-devops/lock` makes the second wait for the first.

use crate::common::*;
use std::collections::BTreeSet;
use std::process::{Command, Stdio};

/// `chap-devops --offline -C <project> <args>` as a plain process, so several can
/// run at the same time.
fn spawn(sandbox: &Sandbox, args: &[&str]) -> std::process::Child {
    Command::new(assert_cmd::cargo::cargo_bin("chap-devops"))
        .env("CHAP_DEVOPS_CACHE_DIR", sandbox.cache.path())
        .env("CHAP_DEVOPS_DATA_DIR", sandbox.cache.path().join("data"))
        .env("CHAP_DEVOPS_NO_DOCKER_PROBE", "1")
        .env_remove("GITHUB_TOKEN")
        .env_remove("GH_TOKEN")
        .current_dir(sandbox.home.path())
        .arg("--offline")
        .arg("-C")
        .arg(sandbox.project())
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("chap-devops starts")
}

#[test]
fn parallel_enables_with_port_auto_all_land_on_different_ports() {
    let sandbox = Sandbox::new();
    let base = port_base();
    sandbox
        .init(&["--models", "none", "--port-base", &base.to_string()])
        .assert()
        .success();

    let ids = [
        "chapkit_ewars_model",
        "chapkit_simple_multistep_model",
        "auto_arima_chapkit",
        "chapkit_rwanda_malaria_bym_model",
    ];
    let children: Vec<_> = ids
        .iter()
        .map(|id| spawn(&sandbox, &["models", "enable", id, "--port", "auto"]))
        .collect();
    for (id, child) in ids.iter().zip(children) {
        let out = child.wait_with_output().expect("chap-devops finishes");
        assert!(
            out.status.success(),
            "{id}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let models = state(&sandbox.project())["models"].clone();
    let mut ports = BTreeSet::new();
    for id in ids {
        let entry = &models[id];
        let port = entry["host_port"]
            .as_u64()
            .unwrap_or_else(|| panic!("{id} has a host port: {entry}"));
        assert!(ports.insert(port), "{id} shares port {port}: {models}");
    }
}

/// `init --force` waits before it reads or removes anything of the old
/// deployment, so the other command finds its files, and its last change is
/// what `init` starts from.
#[test]
fn a_forced_init_touches_nothing_while_another_command_holds_the_lock() {
    use std::io::{BufRead, BufReader, Read};
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox
        .init(&["--models", "chapkit_ewars_model"])
        .assert()
        .success();
    let overlay = dir.join("compose.chapkit-ewars-model.yml");
    let held = std::fs::File::options()
        .write(true)
        .open(dir.join(".chap-devops/lock"))
        .unwrap();
    held.lock().unwrap();

    let path = dir.to_string_lossy().into_owned();
    let mut child = spawn(&sandbox, &["init", &path, "--force"]);
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut line = String::new();
    while !line.contains("waiting for it to finish") {
        line.clear();
        assert!(
            stderr.read_line(&mut line).unwrap() > 0,
            "init never waited"
        );
    }
    assert!(overlay.is_file(), "removed before the lock was free");

    let project = dir.join(".chap-devops/project.yaml");
    let before = state(&dir)["compose_project"].as_str().unwrap().to_string();
    std::fs::write(&project, read(&project).replace(&before, "chapx-changed")).unwrap();
    held.unlock().unwrap();
    let mut rest = String::new();
    stderr.read_to_string(&mut rest).unwrap();
    assert!(child.wait().unwrap().success(), "{rest}");
    assert!(!overlay.is_file(), "the model is not in the new selection");
    assert_eq!(state(&dir)["compose_project"], "chapx-changed");
}

/// A backup or a restore holds services still for their data, so a `restart`
/// waits for it before it reads what runs.
#[test]
fn a_restart_waits_for_the_command_that_holds_the_lock() {
    use std::io::{BufRead, BufReader};
    let sandbox = Sandbox::new();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let lock = std::fs::File::create(sandbox.project().join(".chap-devops").join("lock")).unwrap();
    lock.lock().unwrap();
    let mut child = spawn(&sandbox, &["restart"]);
    let mut said = String::new();
    BufReader::new(child.stderr.take().unwrap())
        .read_line(&mut said)
        .unwrap();
    assert!(said.contains("waiting"), "{said}");
    assert!(child.try_wait().unwrap().is_none(), "it still waits");
    drop(lock);
    child.wait().unwrap();
}
