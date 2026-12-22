//! A DHIS2 that stops while it builds its empty database: `down` warns, and
//! `status` names the way out. Unix only: the stand-in docker is a shell script.

#![cfg(unix)]

use crate::common::*;
use std::path::PathBuf;
use tempfile::TempDir;

/// A `docker` with a running DHIS2 whose database has 420 tables and
/// `migrations` recorded migrations, and whose log says `log`.
fn docker_building_dhis2(migrations: u32, log: &str) -> (TempDir, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().expect("a directory for the fake docker");
    let docker = temp.path().join("docker");
    std::fs::write(
        &docker,
        format!(
            "#!/bin/sh\n\
             case \"$*\" in\n\
             *flyway_schema_history*) echo '420|{migrations}';;\n\
             *' ps '*) echo '{{\"Service\":\"dhis2\",\"State\":\"running\"}}';;\n\
             *' logs '*) echo '{log}';;\n\
             esac\n"
        ),
    )
    .expect("the fake docker");
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755))
        .expect("an executable fake docker");
    let bin = temp.path().to_path_buf();
    (temp, bin)
}

const BUILDING: &str = "Step 1: Add new column";
const FAILED: &str = r#"Migration of schema "public" to version "2.31.1" failed!"#;

fn empty_dhis2(sandbox: &Sandbox) -> (PathBuf, String) {
    sandbox
        .init(&[
            "--only",
            "dhis2",
            "--dhis2-seed",
            "none",
            "--dhis2-port",
            "18798",
        ])
        .assert()
        .success();
    let dir = sandbox.project();
    let name = state(&dir)["compose_project"].as_str().unwrap().to_string();
    (dir, format!("`docker volume rm {name}_dhis2_db`"))
}

#[test]
fn down_warns_when_it_stops_a_dhis2_that_builds_its_database() {
    let sandbox = Sandbox::new();
    let (dir, way_out) = empty_dhis2(&sandbox);
    let stderr = |migrations: u32, log: &str| {
        let (_fake, bin) = docker_building_dhis2(migrations, log);
        let out = chap_with_docker(&sandbox, &dir, &bin, &["down"])
            .assert()
            .success()
            .get_output()
            .clone();
        String::from_utf8(out.stderr).unwrap()
    };
    let building = stderr(0, BUILDING);
    assert!(
        building.contains("still building its empty database") && building.contains(&way_out),
        "{building}"
    );
    // Not when the database is ready, and not when it is broken already: then
    // `down` is the first step of the way out.
    for (migrations, log) in [(324, BUILDING), (0, FAILED)] {
        let quiet = stderr(migrations, log);
        assert!(!quiet.contains("still building"), "{quiet}");
    }
}

#[test]
fn status_names_the_way_out_of_a_half_built_dhis2_database() {
    let sandbox = Sandbox::new();
    let (dir, way_out) = empty_dhis2(&sandbox);
    let (_fake, bin) = docker_building_dhis2(0, FAILED);
    let out = chap_with_docker(&sandbox, &dir, &bin, &["status"])
        .assert()
        .failure()
        .get_output()
        .clone();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stdout.contains("unhealthy"), "{stdout}");
    assert!(
        stderr.contains("half-built") && stderr.contains(&way_out),
        "{stderr}"
    );
}
