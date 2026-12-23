use super::*;

#[test]
fn a_stored_dataset_is_named_by_its_folder() {
    assert_eq!(
        parse("datasets/848a48\ndatasets/b6b607\n\n"),
        ["848a48", "b6b607"]
    );
    assert!(parse("\n").is_empty());
}

#[test]
fn a_chap_core_without_files_is_not_an_error() {
    assert!(not_there(
        "ERROR:  column \"storage_path\" does not exist\nLINE 1: SELECT storage_path"
    ));
    assert!(not_there("ERROR:  relation \"dataset\" does not exist"));
    assert!(!not_there("ERROR:  database \"chap_core\" does not exist"));
}
