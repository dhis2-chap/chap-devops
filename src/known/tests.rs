use super::*;

#[test]
fn a_record_round_trips_and_forgets_by_name() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("deployments.yaml");
    let mut known = BTreeMap::new();
    known.insert("demo-1a2b3c".to_string(), PathBuf::from("/srv/demo"));
    known.insert("hello-4d5e6f".to_string(), PathBuf::from("/srv/hello"));
    write(&path, &known).unwrap();
    assert_eq!(load_from::<BTreeMap<String, PathBuf>>(&path), known);

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains('#'), "keys only: {text}");
}

#[test]
fn an_unreadable_record_is_an_empty_one() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("deployments.yaml");
    assert!(load_from::<BTreeMap<String, PathBuf>>(&path).is_empty());
    std::fs::write(&path, "[not, a, map").unwrap();
    assert!(load_from::<BTreeMap<String, PathBuf>>(&path).is_empty());
}

#[test]
fn a_deployment_is_gone_only_when_that_can_be_proven() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("demo");
    std::fs::write(temp.path().join("notes.txt"), "").unwrap();
    // Deleted from a parent that is still there and holds other files.
    assert_eq!(
        presence("demo-1a2b3c", &dir),
        Presence::Gone(format!(
            "the directory is missing, and {} is still there",
            temp.path().display()
        ))
    );

    let mut project = Project {
        dir: dir.clone(),
        state: Default::default(),
    };
    project.state.compose_project = "demo-1a2b3c".to_string();
    project.save().unwrap();
    assert_eq!(presence("demo-1a2b3c", &dir), Presence::Present);
    // `init --force` wrote a new deployment over it: the old name is gone.
    assert_eq!(
        presence("demo-999999", &dir),
        Presence::Gone("the directory now holds the deployment demo-1a2b3c".to_string())
    );
}

/// The `project.yaml` of a deployment in `dir`.
fn deployment_in(dir: &Path, name: &str) {
    let state = dir.join(".chap-devops");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("project.yaml"),
        format!("compose_project: {name}\n"),
    )
    .unwrap();
}

/// "Permission denied" is not "is not there": the deployment is behind a
/// parent directory without search permission.
#[cfg(unix)]
#[test]
fn a_directory_that_cannot_be_read_is_not_proof() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().join("deploy");
    let dir = parent.join("demo");
    deployment_in(&dir, "demo-1a2b3c");
    let mode = |mode| {
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o600);
    let blocked = dir.try_exists().is_err();
    let found = presence("demo-1a2b3c", &dir);
    mode(0o700);
    // Root reads it all the same, and then it is simply there.
    match blocked {
        true => assert!(
            matches!(&found, Presence::Unsure(why) if why.contains("cannot be read")),
            "{found:?}"
        ),
        false => assert_eq!(found, Presence::Present),
    }
}

/// A deployment that is down and was moved has no container that protects
/// it: it is found beside the old directory, and in a tree that was renamed.
#[test]
fn a_moved_deployment_is_not_gone() {
    let temp = tempfile::tempdir().unwrap();
    deployment_in(&temp.path().join("renamed"), "demo-1a2b3c");
    let found = presence("demo-1a2b3c", &temp.path().join("demo"));
    let Presence::Unsure(why) = &found else {
        panic!("{found:?}");
    };
    let now = crate::ports::real_path(&temp.path().join("renamed"));
    assert!(
        why.contains(&format!("`chap-devops -C {} sync`", now.display())),
        "{why}"
    );

    deployment_in(&temp.path().join("new").join("demo"), "tree-4d5e6f");
    let found = presence("tree-4d5e6f", &temp.path().join("old").join("demo"));
    assert!(matches!(found, Presence::Unsure(_)), "{found:?}");
}

/// A link to a path that is missing points at a disk that is not mounted as
/// often as at a deleted directory.
#[cfg(unix)]
#[test]
fn a_link_to_a_missing_path_is_not_proof() {
    let temp = tempfile::tempdir().unwrap();
    let link = temp.path().join("deploy");
    std::os::unix::fs::symlink(temp.path().join("disk"), &link).unwrap();
    for dir in [link.clone(), link.join("demo")] {
        let found = presence("demo-1a2b3c", &dir);
        assert!(
            matches!(&found, Presence::Unsure(why) if why.contains("symbolic link")),
            "{found:?}"
        );
    }
}

/// A mount point stays when its disk goes, and a disk can mount anywhere
/// (`/srv/data`), so a missing deployment in an empty directory is no proof.
#[test]
fn an_empty_parent_can_be_a_mount_point_with_no_disk() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("demo");
    assert!(absence("demo-1a2b3c", &dir).is_err());
    std::fs::write(temp.path().join("notes.txt"), "").unwrap();
    assert!(absence("demo-1a2b3c", &dir).is_ok());
}

#[test]
fn a_typo_in_another_state_file_keeps_the_deployment() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("demo");
    let mut project = Project {
        dir: dir.clone(),
        state: Default::default(),
    };
    project.state.compose_project = "demo-1a2b3c".to_string();
    project.save().unwrap();
    std::fs::write(
        dir.join(".chap-devops").join("components.yaml"),
        "chap_core: [oops",
    )
    .unwrap();
    assert!(Project::load(&dir).is_err(), "the typo breaks a full load");
    assert_eq!(presence("demo-1a2b3c", &dir), Presence::Present);
}

#[test]
fn an_unreadable_name_or_a_missing_parent_is_not_proof() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("demo");
    std::fs::create_dir_all(dir.join(".chap-devops")).unwrap();
    std::fs::write(
        dir.join(".chap-devops").join("project.yaml"),
        "compose_project: [oops",
    )
    .unwrap();
    assert!(matches!(presence("demo-1a2b3c", &dir), Presence::Unsure(_)));

    // The nearest remaining directory is empty, like a mount point with no
    // disk on it.
    let unmounted = temp.path().join("Volumes").join("Ext").join("demo");
    std::fs::create_dir_all(temp.path().join("Volumes")).unwrap();
    assert!(matches!(
        presence("demo-1a2b3c", &unmounted),
        Presence::Unmounted(_)
    ));
}

/// A tree deleted whole, such as a temporary directory, leaves a directory
/// that still holds other files: the deployment is gone, not unmounted. A
/// known mount place or a filesystem root keeps it.
#[test]
fn a_deleted_tree_is_gone_and_a_mount_place_is_not_proof() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("other-file"), "still here").unwrap();
    let deep = temp.path().join("session").join("scratchpad").join("demo");
    assert!(!could_be_unmounted(&deep));
    assert_eq!(
        presence("demo-1a2b3c", &deep),
        Presence::Gone(format!(
            "the directory is missing, and {} still holds other files",
            temp.path().display()
        ))
    );

    for dir in [
        "/Volumes/chap-devops-no-such-disk/deploy/demo",
        "/mnt/chap-devops-no-such-disk/deploy/demo",
        "/media/chap-devops-no-such-disk/deploy/demo",
        "/run/media/someone/chap-devops-no-such-disk/demo",
        "/chap-devops-no-such-dir/deploy/demo",
    ] {
        assert!(could_be_unmounted(Path::new(dir)), "{dir}");
    }
}

#[test]
fn another_directory_with_the_same_name_is_found_once() {
    let temp = tempfile::tempdir().unwrap();
    let write_name = |dir: &str, name: &str| {
        let path = temp.path().join(dir).join(".chap-devops");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(
            path.join("project.yaml"),
            format!("compose_project: {name}\n"),
        )
        .unwrap();
    };
    write_name("chapx", "chapx-31ab52");
    write_name("chapz", "chapx-31ab52");
    write_name("chapy", "chapy-9f01bc");
    let here = temp.path().join("chapz");
    let candidates = vec![
        temp.path().join("chapx"),
        temp.path().join("chapx/../chapx"),
        temp.path().join("chapy"),
        here.clone(),
        temp.path().join("gone"),
    ];
    let found = same_name("chapx-31ab52", &here, candidates);
    assert_eq!(
        found,
        vec![crate::ports::real_path(&temp.path().join("chapx"))]
    );
    let line = shared_name_line("chapx-31ab52", &found[0]);
    assert!(
        line.ends_with(&format!(
            "use only one of them, or remove {}",
            found[0].display()
        )),
        "{line}"
    );
}

/// Two directories used one name, and the record keeps the last one. The
/// volumes stay while the other one can still need them.
#[test]
fn another_directory_with_the_name_keeps_the_volumes() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("notes.txt"), "").unwrap();
    let prod = temp.path().join("prod");
    let gone = temp.path().join("gone");
    let old = temp.path().join("chap-admin");
    let name = "demo-1a2b3c";
    assert_eq!(still_used_by(name, std::slice::from_ref(&gone)), None);
    deployment_in(&prod, name);
    assert_eq!(
        still_used_by(name, &[prod.clone(), gone]),
        Some(prod.as_path())
    );
    // A deployment that chap-devops did not write has no name to compare.
    std::fs::create_dir(&old).unwrap();
    assert_eq!(
        still_used_by(name, std::slice::from_ref(&old)),
        Some(old.as_path())
    );
}

/// `/Volumes` always holds the system disk, so it says nothing about a
/// deployment at the top of another disk.
#[test]
fn the_top_of_a_disk_is_no_proof() {
    for dir in [
        "/Volumes/Chap",
        "/mnt/chap",
        "/media/user/chap",
        "/run/media/user/chap",
        "/data",
    ] {
        assert!(can_be_a_mount_point(Path::new(dir)), "{dir}");
    }
    assert!(!can_be_a_mount_point(Path::new("/home/user/chap")));
}

/// Each entry protects data, so a damaged file is not an empty record.
#[test]
fn a_damaged_record_of_other_directories_is_an_error() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("deployments-shared.yaml");
    assert!(load_others(&path).unwrap().is_empty());
    std::fs::write(&path, "[not, a, map").unwrap();
    assert!(load_others(&path).is_err());
}

/// The other directory moved too, and nobody ran `sync` in it.
#[test]
fn another_directory_that_moved_keeps_the_volumes() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("notes.txt"), "").unwrap();
    let old = temp.path().join("prod");
    let new = temp.path().join("prod-new");
    deployment_in(&new, "demo-1a2b3c");
    let others = std::slice::from_ref(&old);
    assert_eq!(still_used_by("demo-1a2b3c", others), Some(old.as_path()));
}
