//! A definition from `models add` beside a marketplace entry of the same id.

use super::*;

const EWARS: &str = "chapkit_ewars_model";

/// Enabling an id that the marketplace lists reads the image of the
/// marketplace entry, not what `models add` once recorded about the id.
#[test]
fn a_marketplace_entry_takes_nothing_from_a_leftover_definition() {
    let mut registry = load_embedded().unwrap();
    let (_dir, mut project) = project();
    let definition: crate::project::ManualModel = yaml_serde::from_str(
        "service_id: chapkit-ewars-model\n\
         display_name: Mine\n\
         image: ghcr.io/me/ewars\n\
         tag: sha-1111111\n\
         data_dir: /srv/data\n\
         user: 1234:1234\n\
         added: '2026-09-24'\n",
    )
    .unwrap();
    project.state.manual.insert(EWARS.into(), definition);
    let warnings = registry.with_manual(&project.state.manual);
    assert_eq!(warnings.len(), 1, "{warnings:?}");

    apply(&mut project, &registry, &enable(&[EWARS])).unwrap();
    let model = &project.state.models[EWARS];
    let (version, tag) = stable_pin(&registry, EWARS);
    assert_eq!((&model.version, &model.image_tag), (&version, &tag));
    assert_ne!(model.user, "1234:1234");
    assert_ne!(model.data_dir, "/srv/data");
    // The definition is there, but the model does not run from it.
    assert!(project.state.manual_definition(EWARS).is_none());
}
