//! `chap-devops up` when chap-core's worker cannot write to its volumes,
//! with a fake docker. Unix only: the stand-in is a shell script.

#![cfg(unix)]

use crate::common::*;

const CONFIG: &str = r#"{"services":{"worker":{"image":"worker:1","volumes":[{"type":"volume","source":"logs","target":"/data/logs"},{"type":"volume","source":"runs","target":"/data/runs"}]}}}"#;

/// What `up` printed, and the docker calls it made. `unwritable` is
/// what the check in the worker finds, `chown` how the repair ends.
fn up(unwritable: &str, chown: &str, extra: &[&str]) -> (String, String) {
    use std::os::unix::fs::PermissionsExt;
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--models", "none"]).assert().success();
    let temp = tempfile::tempdir().expect("a directory for the fake docker");
    let log = temp.path().join("calls.log");
    let docker = temp.path().join("docker");
    let script = format!(
        "#!/bin/sh\necho \"$*\" | tr '\\n' ' ' >> '{log}'; echo >> '{log}'\ncase \"$*\" in\n\
         *' config --format json'*) echo '{CONFIG}';;\n\
         *'image inspect'*) echo sha256:abc;;\n\
         *' --entrypoint sh worker '*) echo 1000:1000; {unwritable};;\n\
         *' --entrypoint find worker '*) {chown};;\nesac\nexit 0\n",
        log = log.display()
    );
    std::fs::write(&docker, script).expect("the fake docker");
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).expect("executable");
    let mut args = vec!["up", "--no-preflight"];
    args.extend(extra);
    let out = chap_with_docker(&sandbox, &dir, temp.path(), &args)
        .output()
        .expect("chap-devops runs");
    (
        [out.stdout, out.stderr]
            .map(|text| String::from_utf8_lossy(&text).into_owned())
            .concat(),
        std::fs::read_to_string(&log).unwrap_or_default(),
    )
}

#[test]
fn up_gives_the_volumes_to_the_new_user_of_the_worker_before_it_starts() {
    let (said, calls) = up("echo /data/logs", "true", &[]);
    assert!(
        said.contains("giving /data/logs to the user of chap-core's worker, 1000:1000"),
        "{said}"
    );
    let at = |what: &str| calls.lines().position(|call| call.contains(what));
    let repaired = at("worker /data/logs -xdev -depth -exec chown -h 1000:1000 {} +");
    assert!(repaired.is_some() && repaired < at(" up -d"), "{calls}");
}

#[test]
fn up_leaves_volumes_that_the_worker_can_write_to() {
    let (said, calls) = up("true", "true", &[]);
    assert!(!said.contains("giving"), "{said}");
    assert!(!calls.contains("chown"), "{calls}");
    // Another service alone does not start the worker.
    let (_, calls) = up("echo /data/logs", "true", &["redis"]);
    assert!(!calls.contains("--entrypoint"), "{calls}");
}

#[test]
fn a_repair_that_fails_is_a_warning_and_the_start_goes_on() {
    let (said, calls) = up("echo /data/logs", "echo no >&2; exit 1", &[]);
    assert!(
        said.contains("could not give /data/logs to the user of chap-core's worker (exit 1: no)"),
        "{said}"
    );
    assert!(calls.contains(" up -d"), "{calls}");
}
