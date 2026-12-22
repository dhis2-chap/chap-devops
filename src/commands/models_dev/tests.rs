use super::checkout::has_r_scripts;
use super::*;

const APP: &str = "from chapkit.api import MLServiceBuilder\napp = (\n    MLServiceBuilder()\n)\n";

fn checkout(files: &[(&str, &str)]) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = temp.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    temp
}

#[test]
fn the_app_is_found_at_the_top_and_in_a_package() {
    let top = checkout(&[("main.py", APP), ("other/main.py", APP)]);
    assert_eq!(find_app(top.path()).unwrap(), "main:app");
    let src = checkout(&[("src/my_model/main.py", APP)]);
    assert_eq!(find_app(src.path()).unwrap(), "my_model.main:app");
    let flat = checkout(&[("my_model/main.py", APP)]);
    assert_eq!(find_app(flat.path()).unwrap(), "my_model.main:app");
}

#[test]
fn a_checkout_with_no_single_app_says_what_to_do() {
    // `app` of another framework, and a name that only starts with `app`.
    let none = checkout(&[
        ("main.py", "app = cyclopts.App()\n"),
        ("cli/main.py", "import chapkit\napplication = 1\n"),
    ]);
    assert!(
        find_app(none.path())
            .unwrap_err()
            .contains("--app MODULE:APP")
    );
    let two = checkout(&[("a/main.py", APP), ("src/b/main.py", APP)]);
    let why = find_app(two.path()).unwrap_err();
    assert!(why.contains("a.main:app, b.main:app"), "{why}");
    let mlproject = checkout(&[("MLproject", "name: x\n")]);
    let why = find_app(mlproject.path()).unwrap_err();
    assert!(why.contains("chapkit mlproject run"), "{why}");
}

#[test]
fn the_environment_names_chap_core_and_the_way_back() {
    assert_eq!(
        environment("http://localhost:8700", HOST_GATEWAY, 8081),
        [
            (
                "SERVICEKIT_ORCHESTRATOR_URL",
                "http://localhost:8700/v2/services/$register".to_string()
            ),
            ("SERVICEKIT_HOST", "host.docker.internal".to_string()),
            ("SERVICEKIT_PORT", "8081".to_string()),
        ]
    );
}

#[test]
fn only_the_registration_at_this_address_counts() {
    let service = |url: &str| RegisteredService {
        id: "m".to_string(),
        url: url.to_string(),
        display_name: String::new(),
        version: "1".to_string(),
        last_ping_at: String::new(),
        expires_at: String::new(),
        git_revision: None,
    };
    let services = [service("http://m:8000"), service("http://h:8081/")];
    let found = registration(&services, "m", "http://h:8081").unwrap();
    assert_eq!(found.url, "http://h:8081/");
    assert!(registration(&services, "m", "http://h:9").is_none());
    assert!(registration(&services, "other", "http://h:8081").is_none());
}

#[test]
fn r_scripts_are_seen_one_directory_down() {
    assert!(has_r_scripts(checkout(&[("scripts/train.R", "")]).path()));
    assert!(!has_r_scripts(checkout(&[("main.py", "")]).path()));
}

#[test]
fn a_held_port_is_not_given_to_a_second_model() {
    let first = Port::hold(18794).expect("a free port");
    assert!(Port::hold(18794).is_none());
    drop(first);
    assert!(Port::hold(18794).is_some());
}

/// The warning about a model that is enabled too names a command that exists.
#[test]
fn the_command_that_stops_the_enabled_model_parses() {
    use clap::Parser;
    let command = stop_command("chapkit-ewars-model");
    let cli = crate::cli::Cli::try_parse_from(command.split_whitespace())
        .unwrap_or_else(|e| panic!("`{command}`: {e}"));
    let crate::cli::Command::Docker(args) = cli.command else {
        panic!("`{command}` is not a docker command");
    };
    let crate::cli::DockerSub::Run(run) = args.command else {
        panic!("`{command}` is not the passthrough");
    };
    assert_eq!(run.args, ["stop", "chapkit-ewars-model"]);
}
