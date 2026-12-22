use super::*;
use crate::project::ProjectState;

/// A command that read the state long ago and changes one thing does not
/// write back the rest of what it read over another command's save.
#[test]
fn update_saved_changes_the_state_on_disk_not_the_stale_copy() {
    let temp = tempfile::tempdir().unwrap();
    let mut early = Project {
        dir: temp.path().to_path_buf(),
        state: ProjectState::default(),
    };
    early.save().unwrap();

    // Meanwhile another command saves a change of its own.
    let mut other = Project::load(temp.path()).unwrap();
    other.state.api_port = 8799;
    other.save().unwrap();

    early
        .update_saved(|state| state.chap_image_tag = "v9.9.9".to_string())
        .unwrap();
    let saved = Project::load(temp.path()).unwrap();
    assert_eq!(saved.state.api_port, 8799, "the other save survives");
    assert_eq!(saved.state.chap_image_tag, "v9.9.9");
    assert_eq!(early.state.chap_image_tag, "v9.9.9", "the copy gets it too");
}

/// A command that waits for the lock says who holds it when the holder named
/// itself, and the next holder starts with no name.
#[test]
fn a_waiting_command_names_a_backup_that_holds_the_lock() {
    assert_eq!(
        waiting_line(""),
        "another chap-devops command is changing this deployment; waiting for it to finish"
    );
    assert_eq!(
        waiting_line("`chap-devops backup create`\n"),
        "`chap-devops backup create` is changing this deployment; waiting for it to finish"
    );
    assert!(waiting_line("two\nlines").starts_with("another chap-devops command"));

    let temp = tempfile::tempdir().unwrap();
    Project {
        dir: temp.path().to_path_buf(),
        state: crate::project::ProjectState::default(),
    }
    .save()
    .unwrap();
    let path = temp.path().join(CHAP_DEVOPS_DIR).join(LOCK_FILE);
    {
        let lock = StateLock::acquire(temp.path()).unwrap();
        lock.name_holder("`chap-devops backup create`");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "`chap-devops backup create`"
        );
    }
    let _next = StateLock::acquire(temp.path()).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "",
        "the old name is gone"
    );
}

/// A lost state file reads as an empty one, so a command that changes the
/// deployment would write the loss down. It stops, and names the way back.
#[test]
fn a_lost_state_file_stops_every_command_that_writes() {
    for (file, empty) in [
        (MODELS_FILE, "it has no models"),
        (COMPONENTS_FILE, "it has only chap-core"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let project = Project {
            dir: temp.path().to_path_buf(),
            state: ProjectState::default(),
        };
        project.save().unwrap();
        let path = temp.path().join(CHAP_DEVOPS_DIR).join(file);
        std::fs::remove_file(&path).unwrap();

        let said = Project::find_locked(temp.path()).unwrap_err().to_string();
        assert!(
            said.contains(&format!("`.chap-devops/{file}` is missing")),
            "{said}"
        );
        assert!(
            said.contains("backup restore ARCHIVE --files-only"),
            "{said}"
        );
        assert!(said.contains(empty), "{said}");
        // A restore puts the file back, and an empty file is an answer.
        assert!(Project::find_locked_to_restore(temp.path()).is_ok());
        std::fs::write(&path, "").unwrap();
        assert!(Project::find_locked(temp.path()).is_ok());
    }
}
