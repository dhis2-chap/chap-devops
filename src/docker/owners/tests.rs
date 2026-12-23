use super::*;

#[test]
fn only_the_writable_named_volumes_of_the_service_count() {
    let config = r#"{"services":{"worker":{"image":"ghcr.io/dhis2-chap/chap-worker:v1","volumes":[
        {"type":"volume","source":"logs","target":"/data/logs"},
        {"type":"volume","source":"seed","target":"/seed","read_only":true},
        {"type":"bind","source":"/srv/models","target":"/data/models"}]},
        "chap":{"image":"x","build":{"context":"."}}}}"#;
    let worker = parse_mounts(config, "worker").expect("the worker");
    assert_eq!(
        worker.image.as_deref(),
        Some("ghcr.io/dhis2-chap/chap-worker:v1")
    );
    assert!(!worker.built);
    assert_eq!(worker.volumes, [("logs".into(), "/data/logs".into())]);
    assert!(parse_mounts(config, "chap").expect("chap").built);
    assert_eq!(parse_mounts(config, "ogs"), None);
    assert_eq!(parse_mounts("", "worker"), None);
}

#[test]
fn the_check_names_the_user_and_the_directories() {
    let found = parse_unwritable("1000:1000\n/data/logs\n/data/runs\n").expect("an answer");
    assert_eq!(found.user, "1000:1000");
    assert_eq!(found.dirs, ["/data/logs", "/data/runs"]);
    assert!(parse_unwritable("1000:1000\n").unwrap().dirs.is_empty());
    assert_eq!(parse_unwritable("sh: not found\n"), None);
    assert_eq!(parse_unwritable(""), None);
}
