use super::*;

const LOG: &str = "\
Caused by: org.flywaydb.core.api.exception.FlywayValidateException: Validate failed: Migrations have failed validation
Detected applied migration not resolved locally: 2.42.9.
If you removed this migration intentionally, run repair to mark the migration as deleted.
dhis2-1  | Detected applied migration not resolved locally: 2.42.52.
Detected applied migration not resolved locally: 2.42.44.
";

fn project(tag: &str, env: &str) -> (tempfile::TempDir, Project) {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join(ENV_FILE), env).unwrap();
    let mut project = Project {
        dir: temp.path().to_path_buf(),
        state: Default::default(),
    };
    project.state.components.dhis2.image_tag = tag.to_string();
    (temp, project)
}

#[test]
fn the_newest_unknown_migration_is_read_as_numbers() {
    assert_eq!(unknown_migration(LOG).as_deref(), Some("2.42.52"));
    assert_eq!(unknown_migration("Server startup in [21000] ms"), None);
}

#[test]
fn only_a_full_version_is_a_fixed_tag() {
    for tag in ["2.42", "2.42.7", "master"] {
        assert!(is_moving_tag(tag), "{tag}");
    }
    assert!(!is_moving_tag("2.42.7.1"));
}

#[test]
fn an_image_older_than_the_database_names_the_way_out() {
    let (_temp, moving) = project("2.42", "");
    assert_eq!(
        older_than_database(&moving, "2.42.52"),
        "the DHIS2 image `2.42` on this machine is older than the database, which has migration \
         2.42.52, so DHIS2 does not start; run `chap-devops up --pull` to get the newest build of \
         `2.42`"
    );
    // A pull does not change a full version or another minor version.
    for tag in ["2.42.4.0", "2.41"] {
        let (_temp, fixed) = project(tag, "");
        let line = older_than_database(&fixed, "2.42.52");
        assert!(
            line.ends_with(
                "run `chap-devops components enable dhis2 --tag 2.42`, then `chap-devops up --pull`"
            ),
            "{line}"
        );
    }
    // The tag in `.env` wins, so that is the one to change.
    let (_temp, env) = project("2.42", "DHIS2_IMAGE_TAG=2.42.4.0\n");
    let line = older_than_database(&env, "2.42.52");
    assert!(line.contains("image `2.42.4.0`"), "{line}");
    assert!(
        line.contains("set `DHIS2_IMAGE_TAG=2.42` in `.env`"),
        "{line}"
    );
}
