//! What `chap-devops up` records of the DHIS2 database it creates, and what `dhis2`
//! makes of it after the settings changed.

#![cfg(unix)]

use super::*;

/// A deployment of DHIS2 alone, on the port of the stand-in.
fn dhis2_only(stand_in: &Dhis2StandIn, args: &[&str]) -> (Sandbox, PathBuf) {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    let port = stand_in.port.to_string();
    let mut init = vec!["--only", "dhis2", "--dhis2-port", &port];
    init.extend_from_slice(args);
    sandbox.init(&init).assert().success();
    (sandbox, dir)
}

/// A docker with DHIS2 running, `up` succeeding, and `volumes` in its volume list.
fn docker_with_volumes(volumes: &str) -> (TempDir, PathBuf) {
    docker_script(&format!(
        "*' ps '*) echo '{{\"Service\":\"dhis2\",\"State\":\"running\",\"Health\":\"healthy\"}}';;\n\
         'volume inspect '*) for v in {volumes}; do [ \"$v\" = \"$3\" ] && exit 0; done; exit 1;;\n\
         'volume ls '*) echo '{volumes}';;"
    ))
}

fn up(sandbox: &Sandbox, dir: &std::path::Path, bin: &std::path::Path) {
    chap_with_docker(sandbox, dir, bin, &["up", "--no-preflight"])
        .assert()
        .success();
}

fn record(dir: &std::path::Path) -> yaml_serde::Value {
    yaml(&dir.join(".chap-devops/components.yaml"))["dhis2"]["database"].clone()
}

/// The seed applies once. A tag that moves later changes neither the password
/// of the users nor where the analytics time came from.
#[test]
fn a_tag_that_moves_does_not_change_what_the_database_was_seeded_from() {
    let stand_in = Dhis2StandIn::with(Dhis2State {
        inherited_analytics: true,
        ..Dhis2State::default()
    });
    let (sandbox, dir) = dhis2_only(
        &stand_in,
        &["--dhis2-tag", "2.42", "--dhis2-seed-password", "sekret"],
    );
    let (_fake, bin) = docker_with_volumes("");
    up(&sandbox, &dir, &bin);
    assert_eq!(record(&dir)["seeded"].as_bool(), Some(true));
    assert_eq!(record(&dir)["seed_password"].as_bool(), Some(true));

    // chap-devops knows no dump for this line, so the settings say "no seed" now.
    sandbox
        .components(&["enable", "dhis2", "--tag", "2.43"])
        .assert()
        .success();
    dhis2_chap(&sandbox, &dir, &bin, None, &["show"])
        .assert()
        .success()
        .stdout(predicates::str::contains("(unconfirmed)"))
        .stdout(predicates::str::contains(
            "missing: analytics may never have run on this deployment",
        ));
    // `admin:sekret`, not `admin:district`.
    assert_eq!(stand_in.authorization(), "Basic YWRtaW46c2VrcmV0");

    // The database is still there, so a second `up` records nothing new, and
    // neither does `init --force`.
    let name = yaml(&dir.join(".chap-devops/project.yaml"))["compose_project"]
        .as_str()
        .expect("a compose project")
        .to_string();
    let (_fake, bin) = docker_with_volumes(&format!("{name}_dhis2_db"));
    up(&sandbox, &dir, &bin);
    assert_eq!(record(&dir)["seeded"].as_bool(), Some(true));
    let port = stand_in.port.to_string();
    sandbox
        .init(&["--force", "--only", "dhis2", "--dhis2-port", &port])
        .assert()
        .success();
    assert_eq!(record(&dir)["seed_password"].as_bool(), Some(true));
}

/// A database DHIS2 migrated from empty has no dump to inherit a timestamp
/// from, so what it records was recorded against it and stands as it is.
#[test]
fn dhis2_show_trusts_the_timestamp_where_no_dump_could_have_brought_it() {
    let stand_in = Dhis2StandIn::with(Dhis2State {
        inherited_analytics: true,
        ..Dhis2State::default()
    });
    let (sandbox, dir) = dhis2_only(&stand_in, &["--dhis2-seed", "none"]);
    let (_fake, bin) = docker_with_volumes("");
    let shown = || {
        let mut show = dhis2_chap(&sandbox, &dir, &bin, None, &["show", "--json"]);
        json_of(&mut show)["analytics"].clone()
    };
    // Without a record, chap-devops does not know where the database came from.
    assert_eq!(shown(), "unconfirmed");

    up(&sandbox, &dir, &bin);
    assert_eq!(record(&dir)["seeded"].as_bool(), Some(false));
    assert_eq!(shown(), "recorded");
    dhis2_chap(&sandbox, &dir, &bin, None, &["show"])
        .assert()
        .success()
        .stdout(predicates::str::is_match(r"analytics  2026-06-1\d \d\d:\d\d\n").unwrap())
        .stdout(predicates::str::contains("missing: analytics").not());
}

/// A docker that cannot be asked is no answer about the volume, so nothing is
/// recorded.
#[test]
fn nothing_is_recorded_when_docker_does_not_say_whether_the_database_exists() {
    let stand_in = Dhis2StandIn::new();
    let (sandbox, dir) = dhis2_only(&stand_in, &[]);
    let (_fake, bin) = docker_script("'volume '*) exit 1;;");
    up(&sandbox, &dir, &bin);
    assert!(record(&dir).is_null());
}

/// The record goes with the volume and only with it: it survives a disable and
/// the files of a backup from before the database, and not a `--purge`.
#[test]
fn the_record_stays_as_long_as_the_database() {
    let stand_in = Dhis2StandIn::new();
    let (sandbox, dir) = dhis2_only(&stand_in, &["--dhis2-tag", "2.42"]);
    let (_fake, bin) = docker_with_volumes("");
    let chap = |args: &[&str]| {
        chap_with_docker(&sandbox, &dir, &bin, args)
            .assert()
            .success();
    };
    let out = sandbox.home.path().join("before.tar.gz");
    let archive = out.to_str().expect("a path");
    chap(&["backup", "create", "--no-components", "--out", archive]);
    up(&sandbox, &dir, &bin);

    chap(&["backup", "restore", archive, "--files-only", "--yes"]);
    assert_eq!(record(&dir)["seeded"].as_bool(), Some(true));
    chap(&["components", "disable", "dhis2"]);
    assert_eq!(record(&dir)["seeded"].as_bool(), Some(true));
    let project = yaml(&dir.join(".chap-devops/project.yaml"));
    let name = project["compose_project"].as_str().expect("a project name");
    let (_fake, bin) = docker_with_volumes(&format!("{name}_dhis2_db"));
    chap_with_docker(
        &sandbox,
        &dir,
        &bin,
        &["components", "disable", "dhis2", "--purge"],
    )
    .assert()
    .success();
    assert!(record(&dir).is_null());
}
