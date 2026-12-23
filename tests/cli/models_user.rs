//! What a model runs as, and where its data goes: the values the operator
//! gave, and an image that declares no user.

use crate::common::*;

const EWARS: &str = "chapkit_ewars_model";

/// `--user` and `--data-dir` stay over a later enable that does not give
/// them, as the host port does. A disable ends them.
#[test]
fn a_later_enable_keeps_the_user_and_the_data_dir() {
    let sandbox = Sandbox::new();
    let dir = sandbox.project();
    sandbox
        .init(&["--models", "none", "--port-base", &port_base().to_string()])
        .assert()
        .success();
    let enable = |more: &[&str]| {
        let mut args = vec!["enable", EWARS];
        args.extend(more);
        sandbox.models(&args).assert().success();
        state(&dir)["models"][EWARS].clone()
    };

    enable(&["--user", "1234:1234", "--data-dir", "/srv/data"]);
    let model = enable(&["--port", "auto"]);
    assert_eq!(model["user"], "1234:1234");
    assert_eq!(model["data_dir"], "/srv/data");
    let overlay = yaml(&dir.join("compose.chapkit-ewars-model.yml"));
    assert_eq!(
        overlay["services"]["chapkit-ewars-model"]["user"].as_str(),
        Some("1234:1234")
    );

    // One of the two can move without the other.
    let model = enable(&["--user", "1500:1500"]);
    assert_eq!(model["user"], "1500:1500");
    assert_eq!(model["data_dir"], "/srv/data");

    sandbox.models(&["disable", EWARS]).assert().success();
    let model = enable(&[]);
    assert_ne!(model["user"], "1500:1500");
    assert_ne!(model["data_dir"], "/srv/data");
}

/// An image that declares no user runs as root, for `models add` as for
/// `models enable`: the overlay names no user, and the volume is root's.
#[test]
fn models_add_of_an_image_without_a_user_runs_it_as_root() {
    let (sandbox, dir, port) = added_sandbox(Hub::new().running_as(""));
    sandbox
        .online(port)
        .args([
            "models",
            "add",
            "--yes",
            "https://github.com/chap-models/chapkit_example_manual_model",
        ])
        .assert()
        .success();
    let model = &state(&dir)["models"]["chapkit_example_manual_model"];
    assert_eq!(model["user"], "root");
    let overlay = yaml(&dir.join("compose.chapkit-example-manual-model.yml"));
    assert!(
        overlay["services"]["chapkit-example-manual-model"]
            .get("user")
            .is_none()
    );
    assert_eq!(
        overlay["services"]["chapkit-example-manual-model-init"]["command"][2].as_str(),
        Some("chown -R 0:0 /work/data")
    );
}
