use super::*;
use crate::configs::sync::ModelOutcome;
use crate::project::{EnabledModel, PreviousPin};

fn enabled(previous: bool) -> EnabledModel {
    EnabledModel {
        previous: previous.then(|| PreviousPin {
            version: "1.0.0".to_string(),
            image_tag: "sha-1111111".to_string(),
            image_digest: None,
            user: "chapkit:chapkit".to_string(),
            user_from: Default::default(),
            reads_port: false,
            multi_arch: false,
        }),
        reads_port: false,
        service_id: "m".to_string(),
        image: "ghcr.io/chap-models/m".to_string(),
        image_tag: "sha-2222222".to_string(),
        image_digest: None,
        version: "1.1.0".to_string(),
        channel: None,
        host_port: None,
        bind: None,
        data_dir: "/app/data".to_string(),
        data_dir_given: false,
        user: "chapkit:chapkit".to_string(),
        user_from: Default::default(),
        platform: None,
        multi_arch: false,
        compose_file: "compose.m.yml".to_string(),
    }
}

fn outcome(id: &str, outcome: Outcome) -> ModelOutcome {
    ModelOutcome {
        id: id.to_string(),
        service_id: id.replace('_', "-"),
        outcome,
    }
}

/// A configured model forgets its previous pin, a model whose new version
/// chap-core retired goes back to it, and the others keep it.
#[test]
fn the_outcome_of_the_configure_step_settles_the_previous_pin() {
    let mut project = Project {
        dir: std::path::PathBuf::from("/srv/chap"),
        state: Default::default(),
    };
    for id in ["created", "already", "retired", "not_retired", "fresh"] {
        project
            .state
            .models
            .insert(id.to_string(), enabled(id != "fresh"));
    }
    let failed = |undo| Outcome::Failed {
        error: "HTTP 500".to_string(),
        undo,
    };
    let configured = Folded {
        models: vec![
            outcome(
                "created",
                Outcome::Created {
                    configured: vec!["default".to_string()],
                },
            ),
            outcome("already", Outcome::AlreadyConfigured),
            outcome("retired", failed(Some(Undo::Retired { template_id: 7 }))),
            outcome(
                "not_retired",
                failed(Some(Undo::NotRetired {
                    template_id: 8,
                    error: "HTTP 500".to_string(),
                })),
            ),
            outcome("fresh", Outcome::AlreadyConfigured),
        ],
        error: None,
    };
    assert_eq!(
        decide(&project, &configured),
        [
            Settle::Forget("created".to_string()),
            Settle::Forget("already".to_string()),
            Settle::Restore("retired".to_string()),
        ]
    );
}

/// `up --wait` reads the state before the wait. What another command saved
/// meanwhile stays: a new model, and a model with a newer pin.
#[test]
fn a_change_made_during_the_wait_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(crate::project::CHAP_DEVOPS_DIR)).unwrap();
    let mut project = Project {
        dir: dir.path().to_path_buf(),
        state: Default::default(),
    };
    for id in ["configured", "moved"] {
        project.state.models.insert(id.to_string(), enabled(true));
    }
    project.save().unwrap();

    let mut other = Project::load(dir.path()).unwrap();
    other.state.models.insert("new".to_string(), enabled(false));
    other.state.models.get_mut("moved").unwrap().image_tag = "sha-3333333".to_string();
    other.save().unwrap();

    let ctx = Ctx {
        out: crate::output::Out::default(),
        project_dir: dir.path().to_path_buf(),
        registry: crate::registry::RegistryOptions {
            offline: true,
            ..Default::default()
        },
        cli_version: "0.1.0",
    };
    let configured = Folded {
        models: vec![
            outcome("configured", Outcome::AlreadyConfigured),
            outcome("moved", Outcome::AlreadyConfigured),
        ],
        error: None,
    };
    assert!(settle(&ctx, &mut project, &configured).is_empty());

    let saved = Project::load(dir.path()).unwrap().state.models;
    assert!(saved.contains_key("new"));
    assert_eq!(saved["configured"].previous, None);
    assert!(saved["moved"].previous.is_some());
    assert_eq!(project.state.models, saved);
}
