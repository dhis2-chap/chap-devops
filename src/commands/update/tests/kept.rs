//! What an update keeps: the pin of a model the marketplace gives no version
//! for, the user from `--user`, and the image of a dry run.

use super::*;
use crate::registry::model::VersionStatus;

const EWARS: &str = "chapkit_ewars_model";

/// The plan of `project`, with its warnings.
fn planned(project: &Project, registry: &Registry) -> (Vec<ModelUpdate>, Vec<String>) {
    let mut warnings = Vec::new();
    let rows = plan(project, registry, &no_lookup, &mut warnings);
    (rows, warnings)
}

fn ewars_of(registry: &mut Registry) -> &mut crate::registry::Model {
    registry
        .models
        .iter_mut()
        .find(|m| m.id == EWARS)
        .expect("the marketplace has it")
}

/// Mark the version that the stable channel points at.
fn mark_stable(registry: &mut Registry, status: VersionStatus) -> String {
    let model = ewars_of(registry);
    let stable = model.channels.stable.clone().expect("a stable version");
    let version = model.versions.iter_mut().find(|v| v.version == stable);
    version.expect("the version").status = status;
    stable
}

/// One model the marketplace gives no version for keeps its pin with one
/// warning that has the way out, and the plan still moves the others.
#[test]
fn a_model_without_a_version_to_move_to_keeps_its_pin_and_the_rest_moves() {
    let (_dir, mut project, registry) = project_with(&[EWARS, "auto_arima_chapkit"]);
    let pin = project.state.models[EWARS].version.clone();
    let arima = project.state.models.get_mut("auto_arima_chapkit").unwrap();
    arima.image_tag = "sha-1111111".into();

    let check = |registry: &Registry, warning: &str| {
        let (rows, warnings) = planned(&project, registry);
        assert_eq!(warnings, [warning]);
        let ewars = rows.iter().find(|m| m.id == EWARS).unwrap();
        assert!(!ewars.changed && !ewars.checked);
        assert_eq!(ewars.new_version, pin);
        assert_eq!(state_of(ewars), "unchanged (could not check)");
        let arima = rows.iter().find(|m| m.id == "auto_arima_chapkit").unwrap();
        assert!(arima.changed && arima.checked);
    };

    let mut unlisted = registry.clone();
    unlisted.models.retain(|m| m.id != EWARS);
    check(
        &unlisted,
        &format!(
            "{EWARS} keeps v{pin}, because the marketplace does not list it; \
             `chap-devops models disable {EWARS}` removes it"
        ),
    );

    let mut no_stable = registry.clone();
    let model = ewars_of(&mut no_stable);
    model.channels.stable = None;
    model.channels.latest = "9.0.0".into();
    check(
        &no_stable,
        &format!(
            "{EWARS} keeps v{pin}, because it has no verified version; \
             `chap-devops models enable {EWARS} --channel latest` takes the unverified 9.0.0"
        ),
    );

    let mut unverified = registry.clone();
    let stable = mark_stable(&mut unverified, VersionStatus::Unstable);
    check(
        &unverified,
        &format!(
            "{EWARS} keeps v{pin}, because its stable version {stable} is unstable, not verified; \
             `chap-devops models enable {EWARS} --version {stable}` takes it anyway"
        ),
    );

    let mut yanked = registry.clone();
    let stable = mark_stable(&mut yanked, VersionStatus::Yanked);
    check(
        &yanked,
        &format!(
            "{EWARS} keeps v{pin}, because version {stable} of `{EWARS}` is yanked; \
             `chap-devops models info {EWARS}` lists its versions"
        ),
    );
}

/// The marketplace can list an id that `models add` took before. A model
/// that was enabled from the marketplace is then planned from it, whatever
/// `models-manual.yaml` still says about the id.
#[test]
fn a_marketplace_model_with_a_leftover_definition_follows_its_channel() {
    let (_dir, mut project, registry) = project_with(&[EWARS]);
    let (_other, manual, _) = project_with_manual(Some("main"));
    let definition = manual.state.manual.values().next().unwrap().clone();
    project.state.manual.insert(EWARS.into(), definition);
    project.state.models.get_mut(EWARS).unwrap().image_tag = "sha-1111111".into();

    let (rows, warnings) = planned(&project, &registry);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!rows[0].manual && rows[0].changed);
    assert_ne!(rows[0].new_version, rows[0].new_tag);
}

/// The endpoints of a run that can reach nothing, so only what is recorded
/// counts.
fn unreachable() -> manual::Endpoints {
    manual::Endpoints {
        offline: true,
        docker_probe: false,
        ..manual::Endpoints::default()
    }
}

/// A user from `--user` is the operator's, so a new image does not move it.
#[test]
fn a_user_from_the_flag_stays_over_an_update() {
    let (_dir, mut project, registry) = project_with(&[EWARS]);
    let entry = project.state.models.get_mut(EWARS).unwrap();
    entry.image_tag = "sha-1111111".into();
    entry.user = "1234:1234".into();
    entry.user_from = UserSource::Flag;

    let (mut rows, mut warnings) = planned(&project, &registry);
    assert!(rows[0].changed);
    resolve_users(&project, &mut rows, &unreachable(), &mut warnings);
    assert_eq!(rows[0].new_user, "1234:1234");
    assert_eq!(rows[0].user_from, UserSource::Flag);
    assert_eq!(rows[0].moved_user(), None);
}

/// A dry run pulls no image, so it cannot say which ids an account has. It
/// says that in place of a move to the bare name.
#[test]
fn a_dry_run_says_that_the_update_reads_the_ids() {
    let mut update = row("m");
    update.new_user = "app".into();
    update.user_from = UserSource::ImageConfig;
    update.user_needs_pull = true;
    assert_eq!(
        user_line(&update).as_deref(),
        Some("runs as `app`; the update pulls the image to read its ids")
    );
}
