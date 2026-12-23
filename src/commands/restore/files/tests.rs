use super::*;

fn staged(body: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let chap_devops = temp.path().join(CHAP_DEVOPS_DIR);
    std::fs::create_dir_all(&chap_devops).unwrap();
    let path = chap_devops.join(PROJECT_FILE);
    std::fs::write(&path, body).unwrap();
    (temp, path)
}

const ARCHIVED: &str = "# Managed by chap-devops; change it with the chap-devops commands, not by hand.\n\
                        schema_version: 1\n\
                        compose_project: prod-1a2b3c\n\
                        api_port: 8700\n\
                        future_field: kept\n";

/// The arriving `project.yaml` names this deployment before any file lands,
/// so a restore that stops part-way leaves nothing pointed at the archive's
/// volumes; everything else in it is the archive's.
#[test]
fn the_staged_state_takes_this_deployments_name_before_anything_is_copied() {
    let (temp, path) = staged(ARCHIVED);
    stage_identity(temp.path(), "staging-4d5e6f", false).unwrap();
    let body = std::fs::read_to_string(&path).unwrap();
    assert!(body.starts_with("# Managed by chap-devops;"), "{body}");
    assert!(body.contains("compose_project: staging-4d5e6f"), "{body}");
    assert!(body.contains("future_field: kept"), "{body}");
    assert!(body.contains("api_port: 8700"), "{body}");
}

#[test]
fn adopting_the_identity_leaves_the_archived_name() {
    let (temp, path) = staged(ARCHIVED);
    stage_identity(temp.path(), "staging-4d5e6f", true).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), ARCHIVED);
}

#[test]
fn an_archive_without_a_name_keeps_this_deployments_own() {
    assert_eq!(identity("staging-4d5e6f", "", true), "staging-4d5e6f");
    assert_eq!(
        identity("staging-4d5e6f", "prod-1a2b3c", true),
        "prod-1a2b3c"
    );
    assert_eq!(
        identity("staging-4d5e6f", "prod-1a2b3c", false),
        "staging-4d5e6f"
    );
}

/// A second restore finds the copy of the first one: the copy is the only
/// place that still has the `.env` from before, so the next one gets a number.
#[test]
fn a_copy_of_the_env_is_never_replaced() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let read = |name: &str| std::fs::read(dir.join(name)).unwrap();
    // Not UTF-8, and kept byte for byte.
    let first: &[u8] = b"CDS_API_KEY=mine\xff\n";
    assert_eq!(keep_env(dir, first).unwrap(), ".env.before-restore");
    assert_eq!(keep_env(dir, b"A=2\n").unwrap(), ".env.before-restore-2");
    assert_eq!(keep_env(dir, b"A=3\n").unwrap(), ".env.before-restore-3");
    // One that is kept already needs no second copy.
    assert_eq!(keep_env(dir, b"A=2\n").unwrap(), ".env.before-restore-2");
    assert_eq!(read(".env.before-restore"), first);
    assert_eq!(read(".env.before-restore-2"), b"A=2\n");
    assert!(!dir.join(".env.before-restore-4").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(dir.join(".env.before-restore-2")).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    }
}

/// A `.env` that is there and cannot be read stops the restore: it would be
/// replaced with no copy.
#[test]
fn an_env_that_cannot_be_read_is_not_a_missing_one() {
    let temp = tempfile::tempdir().unwrap();
    assert_eq!(read_env(&temp.path().join(".env")).unwrap(), None);
    std::fs::create_dir(temp.path().join(".env")).unwrap();
    assert!(read_env(&temp.path().join(".env")).is_err());
}

/// A restore that stops after the files is run again, and that run reads the
/// record from the files that are here then.
#[test]
fn the_staged_components_keep_this_deployments_dhis2_record() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join(CHAP_DEVOPS_DIR);
    std::fs::create_dir_all(&state).unwrap();
    let path = state.join(COMPONENTS_FILE);
    std::fs::write(&path, "# header\ndhis2:\n  enabled: true\n  future: kept\n").unwrap();
    let ours = crate::components::Dhis2Component {
        database: Some(crate::components::Dhis2Database {
            seeded: true,
            seed_password: false,
        }),
        ..Default::default()
    };
    stage_dhis2_record(temp.path(), &ours).unwrap();
    let body = std::fs::read_to_string(&path).unwrap();
    assert!(body.starts_with("# header\n"), "{body}");
    assert!(
        body.contains("database:") && body.contains("future: kept"),
        "{body}"
    );

    stage_dhis2_record(temp.path(), &Default::default()).unwrap();
    let body = std::fs::read_to_string(&path).unwrap();
    assert!(!body.contains("database:"), "{body}");
}
