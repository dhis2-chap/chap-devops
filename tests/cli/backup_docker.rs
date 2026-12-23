//! `chap-devops backup` against a docker that does not answer, fails or is
//! stopped part-way, and against an archive that was changed or is not
//! complete: no data goes that chap-devops could not ask about. Unix only: the
//! stand-in docker is a shell script.

#![cfg(unix)]

use crate::common::*;
use serde_json::Value as Json;
use std::path::{Path, PathBuf};
use std::process::Command as Tool;
use tempfile::TempDir;

/// The compose question for the containers that are up, with OGS as the
/// answer.
const OGS_RUNS: &str = r#"*' ps --format json'*) echo '{"Service":"ogs","State":"running"}';;"#;

/// A `docker` that answers with the shell `cases` and exits 0 for the rest.
/// `$T` in a case is a directory of its own. Every call goes to `calls.log`.
struct Fake {
    temp: TempDir,
}

impl Fake {
    fn new(cases: &str) -> Fake {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().expect("a directory for the fake docker");
        let bin = temp.path().join("bin");
        std::fs::create_dir_all(&bin).expect("a bin directory");
        let docker = bin.join("docker");
        let script = format!(
            "#!/bin/sh\nT='{}'\necho \"$*\" >> \"$T/calls.log\"\ncase \"$*\" in\n{cases}\nesac\nexit 0\n",
            temp.path().display()
        );
        std::fs::write(&docker, script).expect("the fake docker");
        std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755))
            .expect("an executable fake docker");
        Fake { temp }
    }

    fn run(&self, sandbox: &Sandbox, dir: &Path, args: &[&str]) -> assert_cmd::Command {
        chap_with_docker(sandbox, dir, &self.temp.path().join("bin"), args)
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.temp.path().join("calls.log")).unwrap_or_default()
    }
}

/// What a finished command printed: stdout, then stderr.
fn said(assert: assert_cmd::assert::Assert) -> (String, String) {
    let out = assert.get_output();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// An archive of the deployment in `dir`, made with a docker in which OGS
/// does not run and its volume holds something.
fn archive_of(sandbox: &Sandbox, dir: &Path) -> PathBuf {
    let out = sandbox.home.path().join("archives");
    std::fs::create_dir_all(&out).unwrap();
    let fake = Fake::new("'run --rm --name '*) echo data;;\n*' pg_dump '*) echo dump;;");
    fake.run(
        sandbox,
        dir,
        &["backup", "create", "--out", out.to_str().unwrap()],
    )
    .assert()
    .success();
    only_archive(&out)
}

/// The archive unpacked, changed by `change`, and packed again.
fn changed(archive: &Path, change: impl Fn(&Path)) -> PathBuf {
    let dir = archive.with_extension("unpacked");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tar = |args: &[&str]| {
        let out = Tool::new("tar").args(args).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    let stage = dir.to_str().unwrap();
    tar(&["-xzf", archive.to_str().unwrap(), "-C", stage]);
    change(&dir);
    let to = archive.with_file_name("changed.tar.gz");
    // Each name on its own: `tar -C DIR .` would store `./name`.
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut args = vec!["-czf", to.to_str().unwrap(), "-C", stage];
    args.extend(names.iter().map(String::as_str));
    tar(&args);
    to
}

/// Docker that is down has not said that a service never started: the
/// archive is written for what it holds, and the run fails with the reason.
#[test]
fn a_backup_with_docker_down_is_not_a_success() {
    for (init, extra, name) in [
        (vec!["--only", "ogs"], vec![], "ogs_data"),
        (
            vec!["--models", "chapkit_ewars_model"],
            vec!["--no-db"],
            "chapkit-ewars-model",
        ),
    ] {
        let sandbox = Sandbox::new();
        let dir = sandbox.project();
        sandbox.init(&init).assert().success();
        let fake = Fake::new("*) echo 'Cannot connect to the Docker daemon' >&2; exit 1;;");
        let mut args = vec!["--json", "backup", "create"];
        args.extend(extra);
        let (stdout, stderr) = said(fake.run(&sandbox, &dir, &args).assert().failure());
        let doc: Json = serde_json::from_str(&stdout).expect("one JSON document");
        let error = doc["error"].as_str().unwrap();
        assert!(
            error.contains(&format!("was written without the data of {name}")),
            "{doc}"
        );
        let causes = doc["causes"].to_string();
        assert!(causes.contains("docker is not answering"), "{doc}");
        assert!(!format!("{stdout}{stderr}").contains("never started"));
        assert!(only_archive(&dir).is_file());
    }
}

/// Without a compose project name, no volume has a name, so nothing was read:
/// that is not a backup of the data either.
#[test]
fn a_backup_without_a_compose_project_name_is_not_a_success() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let path = dir.join(".chap-devops/project.yaml");
    let name = state(&dir)["compose_project"].as_str().unwrap().to_string();
    let body = read(&path).replace(&format!("compose_project: {name}"), "compose_project: ''");
    std::fs::write(&path, body).unwrap();
    let fake = Fake::new("");
    let (_, stderr) = said(
        fake.run(&sandbox, &dir, &["backup", "create"])
            .assert()
            .failure(),
    );
    assert!(
        stderr.contains("`compose_project` is empty in `.chap-devops/project.yaml`"),
        "{stderr}"
    );
}

/// A service that can be running is not read as if it were stopped: without
/// the pause, the copy of its files can be a torn one.
#[test]
fn a_backup_does_not_read_a_volume_when_docker_does_not_say_what_runs() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let fake = Fake::new("*' ps --format json'*) echo 'no such file' >&2; exit 1;;");
    let (_, stderr) = said(
        fake.run(&sandbox, &dir, &["backup", "create"])
            .assert()
            .failure(),
    );
    assert!(
        stderr.contains("docker did not say whether ogs runs"),
        "{stderr}"
    );
    assert!(!fake.calls().contains("run --rm"), "{}", fake.calls());
}

/// The warnings a backup prints while it runs are in the JSON report too.
#[test]
fn json_carries_the_warning_of_a_service_that_stays_paused() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let fake = Fake::new(&format!("{OGS_RUNS}\n*' unpause ogs') exit 1;;"));
    let doc = json_of(&mut fake.run(&sandbox, &dir, &["--json", "backup", "create"]));
    assert!(
        doc["messages"]
            .to_string()
            .contains("could not be started again"),
        "{doc}"
    );
}

/// An answer to `compose ps` that depends on how often it was asked: `$n` is
/// 1 for the question before the pause.
fn ogs_health(health: &str) -> String {
    format!(
        "*' ps --format json'*) n=$(($(cat \"$T/n\" 2>/dev/null || echo 0) + 1)); echo $n > \"$T/n\"; \
         {health}; \
         echo \"{{\\\"Service\\\":\\\"ogs\\\",\\\"State\\\":\\\"running\\\",\\\"Health\\\":\\\"$h\\\"}}\";;"
    )
}

/// How often the fake was asked what runs.
fn asked(fake: &Fake) -> usize {
    fake.calls().matches(" ps --format json").count()
}

/// Docker marks a paused container unhealthy until its next health check, and
/// an `up` in that time fails. The backup waits for a service that was healthy
/// before, and only for that one.
#[test]
fn a_backup_waits_until_a_paused_service_is_healthy_again() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let notice = "waiting for the next health check of ogs";

    let fake = Fake::new(&ogs_health("h=healthy; test $n = 2 && h=unhealthy"));
    let (stdout, stderr) = said(
        fake.run(&sandbox, &dir, &["backup", "create"])
            .assert()
            .success(),
    );
    assert!(stdout.starts_with("wrote "), "{stdout}");
    assert_eq!(stderr.matches(notice).count(), 1, "{stderr}");
    assert!(!stderr.contains("warning:"), "{stderr}");
    assert_eq!(asked(&fake), 3, "{}", fake.calls());

    // Not healthy before the pause, or without a health check: no wait.
    for health in ["h=unhealthy", "h="] {
        let fake = Fake::new(&ogs_health(health));
        let (_, stderr) = said(
            fake.run(&sandbox, &dir, &["backup", "create"])
                .assert()
                .success(),
        );
        assert!(!stderr.contains(notice), "{stderr}");
        assert!(fake.calls().contains(" unpause ogs"), "{}", fake.calls());
        assert_eq!(asked(&fake), 1, "{}", fake.calls());
    }
}

/// The archive is complete before the wait, so Ctrl-C ends the wait and not
/// the backup.
#[test]
fn ctrl_c_during_the_wait_for_health_keeps_the_archive() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let fake = Fake::new(&ogs_health(
        "h=healthy; test $n = 1 || { h=unhealthy; kill -INT $PPID; }",
    ));
    let doc = json_of(&mut fake.run(&sandbox, &dir, &["--json", "backup", "create"]));
    assert!(
        doc["messages"].to_string().contains(
            "the wait for ogs to be healthy again was stopped by Ctrl-C; `chap-devops status`"
        ),
        "{doc}"
    );
    assert!(Path::new(doc["path"].as_str().unwrap()).is_file());
    assert!(!dir.join(".chap-devops/tmp").exists());
}

/// With a compose file missing, compose says nothing about what runs. The
/// restore stops there: "no answer" read as "nothing runs" empties the volume
/// under the running service.
#[test]
fn a_restore_changes_nothing_when_docker_does_not_say_what_runs() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let archive = archive_of(&sandbox, &dir);
    let env = read(&dir.join(".env"));
    std::fs::write(dir.join(".env"), format!("{env}EDH_API_KEY=mine\n")).unwrap();

    let restore = ["backup", "restore", archive.to_str().unwrap(), "--yes"];
    let fake = Fake::new("*' ps --format json'*) echo 'no such file' >&2; exit 1;;");
    let (_, stderr) = said(fake.run(&sandbox, &dir, &restore).assert().failure());
    assert!(
        stderr.contains("cannot tell which services run, so nothing was changed"),
        "{stderr}"
    );
    assert!(stderr.contains("`chap-devops sync`"), "{stderr}");
    let calls = fake.calls();
    assert!(!calls.contains("run --rm"), "{calls}");
    assert!(read(&dir.join(".env")).contains("EDH_API_KEY=mine"));

    // With an answer, the service stops before its volume is emptied. A
    // paused one holds the volume too.
    let paused = OGS_RUNS.replace("running", "paused");
    let fake = Fake::new(&paused);
    let mut args = restore.to_vec();
    args.push("--no-start");
    fake.run(&sandbox, &dir, &args).assert().success();
    let calls = fake.calls();
    let at = |what: &str| {
        calls
            .find(what)
            .unwrap_or_else(|| panic!("{what}: {calls}"))
    };
    assert!(at(" stop ogs") < at("run --rm --name"), "{calls}");
}

/// The copy of the `.env` from before the first restore is the only place
/// that still has it, so the second restore gives its own copy a number.
#[test]
fn a_second_restore_keeps_the_env_copy_of_the_first() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let archive = archive_of(&sandbox, &dir);
    let env = read(&dir.join(".env"));
    let mine = format!("{env}EDH_API_KEY=mine\n");
    let restore = |body: &str| {
        std::fs::write(dir.join(".env"), body).unwrap();
        let args = [
            "--json",
            "backup",
            "restore",
            archive.to_str().unwrap(),
            "--files-only",
            "--yes",
        ];
        json_of(&mut chap_in(&sandbox, &dir, &args))["env_backup"].clone()
    };
    assert_eq!(restore(&mine), ".env.before-restore");
    let second = format!("{env}EDH_API_KEY=other\n");
    assert_eq!(restore(&second), ".env.before-restore-2");
    assert_eq!(read(&dir.join(".env.before-restore")), mine);
    assert_eq!(read(&dir.join(".env.before-restore-2")), second);
}

/// `tar -t` prints a name that is not ASCII in a form of its own, and a `:`
/// is a plain character outside Windows. Both files come back.
#[test]
fn a_file_name_that_tar_prints_in_another_form_is_restored() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let plugins = dir.join("ogs").join("plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    let names = ["b\u{e5}l.csv", "2024-01-01T00:00.csv", "back\\slash.csv"];
    for name in names {
        std::fs::write(plugins.join(name), name).unwrap();
    }
    let archive = archive_of(&sandbox, &dir);
    for locale in ["C", "en_US.UTF-8"] {
        std::fs::remove_dir_all(&plugins).unwrap();
        let args = [
            "backup",
            "restore",
            archive.to_str().unwrap(),
            "--files-only",
            "--yes",
        ];
        chap_in(&sandbox, &dir, &args)
            .env("LC_ALL", locale)
            .assert()
            .success();
        for name in names {
            assert_eq!(read(&plugins.join(name)), name, "LC_ALL={locale}");
        }
    }
}

/// An archive that lacks something its manifest lists stops the restore
/// before a service stops or a file is replaced.
#[test]
fn an_archive_that_is_not_complete_changes_nothing() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let archive = archive_of(&sandbox, &dir);
    let env = read(&dir.join(".env"));
    std::fs::write(dir.join(".env"), format!("{env}EDH_API_KEY=mine\n")).unwrap();
    for (lost, way_out) in [
        ("components/ogs.tar", "`--no-components`"),
        ("files/compose.ogs.yml", "restore from another one"),
    ] {
        let archive = changed(&archive, |stage| {
            std::fs::remove_file(stage.join(lost)).unwrap();
        });
        let fake = Fake::new(OGS_RUNS);
        let args = ["backup", "restore", archive.to_str().unwrap(), "--yes"];
        let (_, stderr) = said(fake.run(&sandbox, &dir, &args).assert().failure());
        let name = lost.trim_start_matches("files/");
        assert!(stderr.contains("does not hold "), "{stderr}");
        assert!(stderr.contains(name), "{stderr}");
        assert!(stderr.contains("nothing was changed"), "{stderr}");
        assert!(stderr.contains(way_out), "{stderr}");
        assert!(!fake.calls().contains(" stop "), "{}", fake.calls());
        assert!(read(&dir.join(".env")).contains("EDH_API_KEY=mine"));
    }
}

/// A member name in the manifest goes to tar and to a file on this machine,
/// so only the names a backup writes are taken.
#[test]
fn an_archive_with_a_changed_member_name_is_refused() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let archive = archive_of(&sandbox, &dir);
    let outside = sandbox.home.path().join("outside");
    std::fs::write(&outside, "kept").unwrap();
    let marker = sandbox.home.path().join("ran");
    let option = format!("--use-compress-program=touch {}", marker.display());
    for path in [option.as_str(), "unpacked/files/evil"] {
        let archive = changed(&archive, |stage| {
            let manifest = stage.join("manifest.yaml");
            let body = read(&manifest).replace("components/ogs.tar", path);
            assert!(body.contains(path));
            std::fs::write(&manifest, body).unwrap();
            let _ = std::fs::remove_file(stage.join("files/evil"));
            std::os::unix::fs::symlink(&outside, stage.join("files/evil")).unwrap();
        });
        let fake = Fake::new(OGS_RUNS);
        let args = ["backup", "restore", archive.to_str().unwrap(), "--yes"];
        fake.run(&sandbox, &dir, &args)
            .assert()
            .failure()
            .stderr(predicates::str::contains(format!("the member `{path}`")));
        assert_eq!(fake.calls(), "");
        assert!(!marker.exists());
        assert_eq!(read(&outside), "kept");
    }
}

/// A restore that fails after the files went in says what it changed, what
/// can be half-written and what it stopped.
#[test]
fn a_restore_that_fails_part_way_says_what_it_changed() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let archive = archive_of(&sandbox, &dir);
    let name = state(&dir)["compose_project"].as_str().unwrap().to_string();
    let fake = Fake::new(&format!(
        "{OGS_RUNS}\n'run --rm --name '*) echo 'tar: short read' >&2; exit 1;;"
    ));
    let args = ["backup", "restore", archive.to_str().unwrap(), "--yes"];
    let (_, stderr) = said(fake.run(&sandbox, &dir, &args).assert().failure());
    assert!(
        stderr.contains("error: the restore did not finish: restored "),
        "{stderr}"
    );
    assert!(
        stderr.contains(&format!(
            " files; the volume {name}_ogs_data may be empty or incomplete; ogs was stopped and \
             does not run; fix the cause, then run `chap-devops backup restore` again"
        )),
        "{stderr}"
    );
    assert!(stderr.contains("tar: short read"), "{stderr}");
}

/// Ctrl-C in a refill removes the container that writes and the stage, which
/// holds `.env` and the volume, and says what the restore leaves.
#[test]
fn ctrl_c_during_a_restore_says_what_it_leaves_and_removes_the_stage() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let archive = archive_of(&sandbox, &dir);
    let fake = Fake::new(&format!(
        "{OGS_RUNS}\n'run --rm --name '*) kill -INT $PPID; sleep 1; exit 130;;"
    ));
    let args = ["backup", "restore", archive.to_str().unwrap(), "--yes"];
    let (_, stderr) = said(fake.run(&sandbox, &dir, &args).assert().code(130));
    assert!(stderr.contains("stopped by Ctrl-C; restored "), "{stderr}");
    assert!(
        stderr.contains("_ogs_data may be empty or incomplete; ogs was stopped and does not run"),
        "{stderr}"
    );
    let calls = fake.calls();
    assert!(calls.contains("rm -f chap-devops-volume-"), "{calls}");
    assert!(!calls.contains(" up -d"), "{calls}");
    assert!(!dir.join(".chap-devops/tmp").exists());
}

/// Two deployments with a chap-core database, and an archive of the first one.
fn a_takeover(sandbox: &Sandbox) -> (PathBuf, PathBuf, String) {
    let source = sandbox.project();
    sandbox.init(&["--models", "none"]).assert().success();
    let out = sandbox.home.path().join("archives");
    std::fs::create_dir_all(&out).unwrap();
    let up = Fake::new(
        "*' ps --format json'*) echo '{\"Service\":\"postgres\",\"State\":\"running\"}';;\n\
         *' pg_dump '*) echo dump;;",
    );
    let create = ["backup", "create", "--out", out.to_str().unwrap()];
    up.run(sandbox, &source, &create).assert().success();
    let target = sandbox.home.path().join("chapy");
    let mut init = sandbox.chap();
    init.arg("init").arg(&target).args(["--models", "none"]);
    init.assert().success();
    let name = state(&source)["compose_project"]
        .as_str()
        .unwrap()
        .to_string();
    (target, only_archive(&out), name)
}

/// `--adopt-identity` leaves the containers of the old name with no
/// directory, so all of them stop first, and the database is started under
/// the new name.
#[test]
fn a_takeover_stops_the_old_deployment_and_starts_postgres_under_the_new_name() {
    let sandbox = Sandbox::new();
    let (target, archive, name) = a_takeover(&sandbox);
    let old = state(&target)["compose_project"]
        .as_str()
        .unwrap()
        .to_string();
    // Everything runs until `stop`, and postgres again after its `up`.
    let fake = Fake::new(
        "*' ps --format json'*) if test -e \"$T/pg\" || test ! -e \"$T/stopped\"; then \
         echo '{\"Service\":\"postgres\",\"State\":\"running\"}'; fi; \
         test -e \"$T/stopped\" || echo '{\"Service\":\"redis\",\"State\":\"running\"}';;\n\
         *' stop') touch \"$T/stopped\";;\n\
         *' up -d postgres') touch \"$T/pg\";;",
    );
    let args = [
        "backup",
        "restore",
        archive.to_str().unwrap(),
        "--adopt-identity",
        "--no-start",
        "--yes",
    ];
    let (stdout, _) = said(fake.run(&sandbox, &target, &args).assert().success());
    assert!(
        stdout.contains(&format!("leaves      the containers and volumes of {old}")),
        "{stdout}"
    );
    assert_eq!(state(&target)["compose_project"], name.as_str());
    let calls = fake.calls();
    let stop = calls.lines().position(|call| call.ends_with(" stop"));
    let up = calls
        .lines()
        .position(|call| call.ends_with(" up -d postgres"));
    let load = calls.lines().position(|call| call.contains(" pg_restore "));
    assert!(stop.is_some() && stop < up && up < load, "{calls}");
}

/// The dump loads into a new database, which replaces the current one only
/// when the load is complete.
#[test]
fn a_restore_replaces_the_database_only_after_a_complete_load() {
    let sandbox = Sandbox::new();
    let (target, archive, _) = a_takeover(&sandbox);
    let up = "*' ps --format json'*) echo \
              '{\"Service\":\"postgres\",\"State\":\"running\",\"Health\":\"healthy\"}';;\n";
    let args = [
        "backup",
        "restore",
        archive.to_str().unwrap(),
        "--db-only",
        "--no-start",
        "--yes",
    ];

    let fake = Fake::new(up);
    fake.run(&sandbox, &target, &args).assert().success();
    let calls = fake.calls();
    let at = |what: &str| calls.lines().position(|call| call.contains(what));
    let (made, loaded, renamed) = (
        at("CREATE DATABASE \"chap_core_restore\""),
        at(" pg_restore -U chap -d chap_core_restore "),
        at("RENAME TO \"chap_core\""),
    );
    assert!(
        made.is_some() && made < loaded && loaded < renamed,
        "{calls}"
    );

    let fake = Fake::new(&format!(
        "{up}*' pg_restore '*) echo 'pg_restore: error: out of shared memory' >&2; exit 1;;"
    ));
    let (_, stderr) = said(fake.run(&sandbox, &target, &args).assert().failure());
    assert!(
        stderr.contains("the chap_core database was not changed"),
        "{stderr}"
    );
    let calls = fake.calls();
    assert!(!calls.contains("RENAME TO"), "{calls}");
    let last = calls.lines().last().unwrap();
    assert!(
        last.contains("DROP DATABASE IF EXISTS \"chap_core_restore\""),
        "{calls}"
    );
}

/// chap-core and its worker hold still from before the dump until the datasets
/// volume is read, and the archive brings the volume back with the database.
#[test]
fn the_datasets_are_in_the_backup_and_the_restore_of_the_database() {
    let sandbox = Sandbox::new();
    let source = sandbox.project();
    sandbox.init(&["--models", "none"]).assert().success();
    let out = sandbox.home.path().join("archives");
    std::fs::create_dir_all(&out).unwrap();
    let volume = tempfile::tempdir().unwrap();
    std::fs::create_dir(volume.path().join("848a")).unwrap();
    let up = "*' ps --format json'*) for s in postgres chap worker; do \
              echo \"{\\\"Service\\\":\\\"$s\\\",\\\"State\\\":\\\"running\\\"}\"; done;;\n";
    let fake = Fake::new(&format!(
        "{up}*' pg_dump '*) echo dump;;\n\
         *'SELECT storage_path'*) echo datasets/848a; echo datasets/gone;;\n\
         'run --rm --name '*) tar cf - -C '{}' .;;",
        volume.path().display()
    ));
    let create = ["backup", "create", "--out", out.to_str().unwrap()];
    let (_, stderr) = said(fake.run(&sandbox, &source, &create).assert().success());
    assert!(
        stderr.contains("1 of 2 datasets have no files in chap-core's `datasets` volume"),
        "{stderr}"
    );
    let calls = fake.calls();
    let at = |what: &str| calls.lines().position(|call| call.contains(what));
    for service in ["chap", "worker"] {
        let paused = at(&format!(" pause {service}"));
        let resumed = at(&format!(" unpause {service}"));
        assert!(paused.is_some() && paused < at(" pg_dump "), "{calls}");
        assert!(at("run --rm --name ") < resumed, "{calls}");
    }

    // chap-core can hold a lock while it is paused, so no question waits for
    // one without a limit.
    assert!(calls.contains("--lock-wait-timeout=20s"), "{calls}");
    assert!(
        calls.contains("-e PGOPTIONS=-c lock_timeout=20s"),
        "{calls}"
    );

    let archive = only_archive(&out);
    let restore = |archive: &Path| {
        let args = [
            "backup",
            "restore",
            archive.to_str().unwrap(),
            "--db-only",
            "--no-start",
            "--yes",
        ];
        fake.run(&sandbox, &source, &args).assert()
    };
    let (stdout, _) = said(restore(&archive).success());
    assert!(
        stdout.contains("the chap_core database and its datasets"),
        "{stdout}"
    );
    // An archive that lost the files changes nothing.
    let without = changed(&archive, |dir| {
        std::fs::remove_file(dir.join("db/datasets.tar")).unwrap();
    });
    let (_, stderr) = said(restore(&without).failure());
    assert!(
        stderr.contains("does not hold db/datasets.tar") && stderr.contains("nothing was changed"),
        "{stderr}"
    );
}

/// The name an archive brings can be in use by the deployment it came from:
/// its database is not replaced while it runs.
#[test]
fn a_takeover_of_a_name_that_runs_is_refused() {
    let sandbox = Sandbox::new();
    let (target, archive, name) = a_takeover(&sandbox);
    let before = read(&target.join(".env"));
    let args = [
        "backup",
        "restore",
        archive.to_str().unwrap(),
        "--adopt-identity",
        "--yes",
    ];
    let filter = format!("'ps -q --filter label=com.docker.compose.project={name}'");
    for (answer, want) in [
        (
            "echo 0123456789ab",
            format!("`docker compose -p {name} stop`"),
        ),
        ("exit 1", "docker is not answering".to_string()),
    ] {
        let fake = Fake::new(&format!("{filter}) {answer};;"));
        let (_, stderr) = said(fake.run(&sandbox, &target, &args).assert().failure());
        assert!(stderr.contains(&want), "{stderr}");
        assert!(!fake.calls().contains(" stop"), "{}", fake.calls());
        assert_eq!(read(&target.join(".env")), before);
    }
}

/// A warning of a restore is in the JSON report, not only on stderr.
#[test]
fn json_carries_the_warnings_of_a_restore() {
    let sandbox = Sandbox::new();
    let (target, archive, _) = a_takeover(&sandbox);
    let archive = changed(&archive, |stage| {
        let path = stage.join("files/.chap-devops/project.yaml");
        let body: String = read(&path)
            .lines()
            .filter(|line| !line.starts_with("compose_project:"))
            .map(|line| format!("{line}\n"))
            .collect();
        std::fs::write(&path, body).unwrap();
    });
    let args = [
        "--json",
        "backup",
        "restore",
        archive.to_str().unwrap(),
        "--adopt-identity",
        "--files-only",
        "--yes",
    ];
    let doc = json_of(&mut chap_in(&sandbox, &target, &args));
    assert!(
        doc["messages"]
            .to_string()
            .contains("the archive records no compose project name"),
        "{doc}"
    );
}

/// The database volume keeps its password, so `.env` must keep it too, also
/// after a restore that stopped at a file and ran again.
#[test]
fn a_restore_that_fails_at_a_file_keeps_the_database_password() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs"]).assert().success();
    let archive = archive_of(&sandbox, &dir);
    let line = |body: &str| {
        body.lines()
            .find(|l| l.starts_with("POSTGRES_PASSWORD="))
            .map(str::to_string)
            .expect("a password")
    };
    let env = read(&dir.join(".env"));
    let mine = "POSTGRES_PASSWORD=this-volume-has-it";
    std::fs::write(dir.join(".env"), env.replace(&line(&env), mine)).unwrap();

    // A directory where a file goes: the copy stops there.
    let config = dir.join("ogs").join("geoservice.yaml");
    std::fs::remove_file(&config).unwrap();
    std::fs::create_dir(&config).unwrap();
    let archive = archive.to_str().unwrap();
    let args = ["backup", "restore", archive, "--files-only", "--yes"];
    let failed = chap_in(&sandbox, &dir, &args).assert().failure();
    let (_, stderr) = said(failed);
    assert!(stderr.contains(".env.before-restore"), "{stderr}");
    assert_eq!(line(&read(&dir.join(".env"))), mine);

    std::fs::remove_dir(&config).unwrap();
    chap_in(&sandbox, &dir, &args).assert().success();
    assert_eq!(line(&read(&dir.join(".env"))), mine);
}

/// A paused OGS holds the writer lease of its store, and an OGS restored from
/// that copy refuses to start. So it stops, before the first volume is read,
/// and starts after the store was read.
#[test]
fn a_backup_stops_the_ogs_that_writes_to_the_store() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox.init(&["--only", "ogs,s3"]).assert().success();
    let fake = Fake::new(
        "*' ps --format json'*) echo '{\"Service\":\"ogs\",\"State\":\"running\"}'; \
         echo '{\"Service\":\"s3\",\"State\":\"running\"}';;\n'run --rm '*) echo data;;",
    );
    let out = sandbox.home.path().join("archives");
    std::fs::create_dir_all(&out).unwrap();
    let args = ["backup", "create", "--out", out.to_str().unwrap()];
    fake.run(&sandbox, &dir, &args).assert().success();
    let calls = fake.calls();
    let at = |what: &str| {
        calls
            .find(what)
            .unwrap_or_else(|| panic!("no {what}: {calls}"))
    };
    // The last call for a volume reads it; one before that asks its size.
    let read = |volume: &str| calls.rfind(volume).expect("a read of the volume");
    assert!(
        at(" stop --timeout 120 ogs") < read("_ogs_data:"),
        "{calls}"
    );
    assert!(read("_s3_data:") < at(" start ogs"), "{calls}");
    // Docker marks a paused store unhealthy, and compose then does not start OGS.
    assert!(at(" start s3") < at(" start ogs"), "{calls}");
    assert!(!calls.contains(" pause "), "{calls}");
}

/// The credentials of a volume stay with the volume: a restore keeps this
/// deployment's S3 keys while its store is here, and takes the archive's when
/// there is no volume that needs others.
#[test]
fn a_restore_keeps_the_s3_keys_only_for_a_store_that_is_here() {
    let keys = |dir: &Path| -> Vec<String> {
        read(&dir.join(".env"))
            .lines()
            .filter(|line| line.starts_with("S3_") || line.starts_with("DHIS2_DB_PASSWORD"))
            .map(str::to_string)
            .collect()
    };
    for (volume, kept) in [
        ("*) ;;", true),
        ("*) echo 'no such volume' >&2; exit 1;;", false),
    ] {
        let from = Sandbox::new();
        from.init(&["--only", "ogs,s3,dhis2"]).assert().success();
        let theirs = keys(&from.project());
        let out = from.home.path().join("backup.tar.gz");
        let out = out.to_str().unwrap();
        chap_in(
            &from,
            &from.project(),
            &["backup", "create", "--no-components", "--out", out],
        )
        .assert()
        .success();

        let to = Sandbox::new();
        to.init(&["--only", "ogs,s3,dhis2"]).assert().success();
        let ours = keys(&to.project());
        assert_eq!(ours.len(), 3, "{ours:?}");
        let fake = Fake::new(&format!("'volume inspect '{volume}"));
        let args = ["backup", "restore", out, "--files-only", "--yes"];
        fake.run(&to, &to.project(), &args).assert().success();
        assert_eq!(keys(&to.project()), if kept { ours } else { theirs });
    }
}
