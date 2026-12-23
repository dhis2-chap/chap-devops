use super::super::test_support::*;
use super::*;

/// The tag the `user` checks are asked about in these tests.
const IMAGE_REF: &str = "ghcr.io/chap-models/chapkit_ewars_model:sha-fa880a1";

/// The platform every other model image has.
const AMD64: &str = "linux/amd64";

/// The `user <service>` line: what the overlay runs the model as, against
/// what the pulled image says it runs as.
#[test]
fn a_models_user_is_checked_against_the_image_it_pins() {
    // The image declares `USER chapkit`; the entry records the numbers
    // that resolves to, so the two agree.
    let ok = user_check(
        "chapkit_ewars_model",
        "chapkit-ewars-model",
        Some((IMAGE_REF, AMD64)),
        "1000:1000",
        Some("chapkit"),
    );
    assert_eq!(ok.status, Status::Ok);
    assert_eq!(ok.id, "user-chapkit-ewars-model");
    assert_eq!(ok.name, "user chapkit-ewars-model");
    assert!(ok.detail.contains("as the image declares"), "{ok:?}");
    assert_eq!(ok.fix, None);

    // Root, however it is spelled on either side. An empty `User` is one
    // of those spellings: the parser has already ruled out the empty
    // config that only looks like root.
    for declared in ["root", "", "0:0"] {
        let check = user_check("m", "m", Some((IMAGE_REF, AMD64)), "root", Some(declared));
        assert_eq!(check.status, Status::Ok, "{declared:?} {check:?}");
    }

    // The bug this check exists for: an image that runs as root under an
    // overlay that hands it an unprivileged uid.
    let wrong = user_check(
        "auto_arima_chapkit",
        "auto-arima-chapkit",
        Some((IMAGE_REF, AMD64)),
        "1000:1000",
        Some("root"),
    );
    assert_eq!(wrong.status, Status::Warn);
    assert!(
        wrong
            .detail
            .contains("1000:1000, but the image runs as root"),
        "{wrong:?}"
    );
    assert_eq!(
        wrong.fix.as_deref(),
        Some(
            "run `chap-devops models enable auto_arima_chapkit` to read the \
                 user off the image again, or `chap-devops update`"
        )
    );

    // Nothing to ask: the image is not in the image store for the platform of
    // the overlay, which is also what a host that has pulled nothing yet
    // looks like.
    let absent = user_check("m", "m", Some((IMAGE_REF, AMD64)), "1000:1000", None);
    assert_eq!(absent.status, Status::Skip);
    assert!(
        absent.detail.contains(&format!(
            "{IMAGE_REF} is not in the local image store for linux/amd64"
        )),
        "{absent:?}"
    );
    assert_eq!(
        absent.fix.as_deref(),
        Some(
            "run `chap-devops docker pull`, or `docker pull --platform linux/amd64 \
                 ghcr.io/chap-models/chapkit_ewars_model:sha-fa880a1`"
        )
    );

    // No daemon to ask is a different reason, and no pull would fix it.
    let no_cli = user_check("m", "m", None, "1000:1000", None);
    assert_eq!(no_cli.status, Status::Skip);
    assert!(no_cli.detail.contains("no docker daemon"), "{no_cli:?}");
    assert_eq!(no_cli.fix, None);

    // And an account name only the image can resolve proves nothing about
    // the numbers recorded beside it.
    let opaque = user_check(
        "m",
        "m",
        Some((IMAGE_REF, AMD64)),
        "10001:10001",
        Some("app"),
    );
    assert_eq!(opaque.status, Status::Skip);
    assert!(opaque.detail.contains("`app`"), "{opaque:?}");
}

/// One line per enabled model, and none at all without a docker CLI to
/// ask.
#[test]
fn the_user_checks_cover_every_enabled_model() {
    let entry = crate::project::EnabledModel {
        previous: None,
        reads_port: false,
        service_id: "chapkit-ewars-model".into(),
        image: "ghcr.io/chap-models/chapkit_ewars_model".into(),
        image_tag: "sha-fa880a1".into(),
        image_digest: None,
        version: "1.0.0".into(),
        channel: None,
        host_port: None,
        bind: None,
        data_dir: "/app/data".into(),
        data_dir_given: false,
        user: "1000:1000".into(),
        user_from: Default::default(),
        platform: Some(AMD64.into()),
        multi_arch: false,
        compose_file: "compose.chapkit-ewars-model.yml".into(),
    };
    let mut project = Project {
        dir: std::path::PathBuf::from("/tmp/chapx"),
        state: crate::project::ProjectState {
            models: std::collections::BTreeMap::from([("chapkit_ewars_model".to_string(), entry)]),
            ..crate::project::ProjectState::default()
        },
    };
    let checks = user_checks_with(&project, true, &|reference, platform| {
        assert_eq!(platform, AMD64);
        reference
            .contains("ewars")
            .then(|| ("root".to_string(), "/app".to_string()))
    });
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].id, "user-chapkit-ewars-model");
    assert_eq!(checks[0].status, Status::Warn);

    // Without a daemon nothing is asked, but the line is still there.
    let skipped = user_checks_with(&project, false, &|_, _| panic!("no daemon, no question"));
    assert_eq!(skipped[0].status, Status::Skip);
    assert!(
        skipped[0].detail.contains("no docker daemon"),
        "{skipped:?}"
    );

    // A daemon that cannot answer for the amd64 variant - an arm64 host
    // that has pulled nothing, or has pulled only its own architecture -
    // names the pull that would let the line be answered.
    let unknown = user_checks_with(&project, true, &|_, _| None);
    assert_eq!(unknown[0].status, Status::Skip);
    assert!(
        unknown[0]
            .detail
            .contains("chapkit_ewars_model:sha-fa880a1 is not in the local image store for"),
        "{unknown:?}"
    );
    assert!(
        unknown[0]
            .fix
            .as_deref()
            .is_some_and(|fix| fix.contains("chap-devops docker pull")),
        "{unknown:?}"
    );

    // An image that is multi-arch runs as this machine's own platform, so
    // that is the one asked about and the one to pull.
    let model = project.state.models.get_mut("chapkit_ewars_model").unwrap();
    model.multi_arch = true;
    let native = host_platform();
    let multi = user_checks_with(&project, true, &|_, platform| {
        assert_eq!(platform, native);
        None
    });
    let pull = format!("docker pull --platform {native} ");
    assert!(
        multi[0].fix.as_deref().unwrap().contains(&pull),
        "{multi:?}"
    );

    // A local image is built, not pulled.
    let model = project.state.models.get_mut("chapkit_ewars_model").unwrap();
    model.image = "my-model".into();
    model.image_tag = "dev".into();
    let local = user_checks_with(&project, true, &|_, _| None);
    let fix = local[0].fix.as_deref().unwrap();
    assert!(
        fix.contains("docker build") && !fix.contains("pull"),
        "{fix}"
    );

    // A deployment with no models has no such lines.
    project.state.models.clear();
    assert!(user_checks_with(&project, true, &|_, _| None).is_empty());
}

#[test]
fn the_component_images_are_the_ones_the_enabled_set_pulls() {
    assert!(component_images(&Components::default(), "").is_empty());

    let mut components = Components::default();
    components.set_enabled(crate::components::Component::Ogs, true);
    components.set_enabled(crate::components::Component::S3, true);
    components.set_enabled(Component::Dhis2, true);
    assert_eq!(
        component_images(&components, ""),
        vec![
            (
                "ogs".to_string(),
                "ghcr.io/dhis2/open-geo-service:main".to_string()
            ),
            ("s3".to_string(), "rustfs/rustfs:latest".to_string()),
            // The web image, at the tag the component records. Its PostGIS
            // database and its alpine one-shot are exact references in this
            // binary, so there is no tag of theirs to get wrong.
            ("dhis2".to_string(), "dhis2/core:2.42".to_string()),
        ]
    );
    assert!(
        !component_images(&components, "")
            .iter()
            .any(|(_, reference)| reference.contains("postgis")),
        "the database image has no tag a deployment can move"
    );
}

#[test]
fn a_component_image_is_checked_for_existence_not_for_amd64() {
    // Both component images are multi-arch and no overlay pins a platform,
    // so a manifest that answers at all is the whole verdict.
    let arm_only = r#"{"manifests":[{"platform":{"os":"linux","architecture":"arm64"}}]}"#;
    let check = component_image_verdict(
        "ogs",
        "ghcr.io/dhis2/open-geo-service:main",
        &Outcome::Done {
            ok: true,
            stdout: arm_only.to_string(),
            stderr: String::new(),
        },
    );
    assert_eq!(check.status, Status::Ok);
    assert_eq!(check.id, "image-ogs");

    let missing = component_image_verdict(
        "ogs",
        "ghcr.io/dhis2/open-geo-service:nope",
        &Outcome::Done {
            ok: false,
            stdout: String::new(),
            stderr: "manifest unknown".to_string(),
        },
    );
    assert_eq!(missing.status, Status::Fail);
    assert!(missing.detail.contains("manifest unknown"));
    assert!(missing.fix.unwrap().contains("OGS_IMAGE_TAG"));

    assert_eq!(
        component_image_verdict("s3", "rustfs/rustfs:latest", &Outcome::Missing).status,
        Status::Skip
    );
}

#[test]
fn an_image_that_is_not_there_names_the_model_to_re_resolve() {
    let check = image_verdict(
        "chapkit_ewars_model",
        "chapkit-ewars-model",
        "ghcr.io/chap-models/chapkit_ewars_model:sha-fa880a1",
        AMD64,
        &done(false, "", "manifest unknown"),
    );
    assert_eq!(check.status, Status::Fail);
    assert_eq!(check.id, "image-chapkit-ewars-model");
    assert!(
        check.detail.contains("manifest unknown"),
        "{}",
        check.detail
    );
    assert_eq!(
        check.fix.unwrap(),
        "run `chap-devops models enable chapkit_ewars_model` to resolve the pin again"
    );

    let list = r#"{"manifests":[{"platform":{"architecture":"amd64","os":"linux"}}]}"#;
    let check = image_verdict("m", "svc", "ghcr.io/x:1", AMD64, &done(true, list, ""));
    assert_eq!(check.status, Status::Ok);
    assert!(check.detail.contains("linux/amd64"));

    let arm = r#"{"manifests":[{"platform":{"architecture":"arm64","os":"linux"}}]}"#;
    let check = image_verdict("m", "svc", "ghcr.io/x:1", AMD64, &done(true, arm, ""));
    assert_eq!(check.status, Status::Warn);
    assert!(check.fix.unwrap().contains("chap-devops models enable m"));

    // The overlay of a multi-arch model runs the arm64 image.
    let check = image_verdict(
        "m",
        "svc",
        "ghcr.io/x:1",
        "linux/arm64",
        &done(true, arm, ""),
    );
    assert_eq!(check.status, Status::Ok);
    assert_eq!(check.detail, "ghcr.io/x:1 (linux/arm64)");

    // An old CLI that hides `docker manifest` cannot answer, which is not
    // the same as the tag being gone.
    let check = image_verdict(
        "m",
        "svc",
        "ghcr.io/x:1",
        AMD64,
        &done(
            false,
            "",
            "docker manifest is only supported on a Docker cli with \
                  experimental cli features enabled",
        ),
    );
    assert_eq!(check.status, Status::Skip);
    assert_eq!(
        image_verdict("m", "svc", "r", AMD64, &Outcome::TimedOut).status,
        Status::Skip
    );
    assert_eq!(
        image_verdict("m", "svc", "r", AMD64, &Outcome::Missing).status,
        Status::Skip
    );
}

/// A registry that refuses or fails says nothing about the tag: a warning
/// that quotes it, while a manifest that does not exist still fails.
#[test]
fn only_a_missing_manifest_fails_an_image_line() {
    let limited = image_verdict(
        "chapkit_ewars_model",
        "chapkit-ewars-model",
        "ghcr.io/chap-models/chapkit_ewars_model:sha-1",
        AMD64,
        &done(false, "", "toomanyrequests: retry later"),
    );
    assert_eq!(limited.status, Status::Warn, "{limited:?}");
    assert!(limited.detail.contains("toomanyrequests"), "{limited:?}");

    let missing = image_verdict(
        "chapkit_ewars_model",
        "chapkit-ewars-model",
        "ghcr.io/chap-models/chapkit_ewars_model:sha-1",
        AMD64,
        &done(false, "", "manifest unknown: manifest unknown"),
    );
    assert_eq!(missing.status, Status::Fail, "{missing:?}");

    let hub = component_image_verdict("dhis2", "dhis2/core:2.42", &done(false, "", "unauthorized"));
    assert_eq!(hub.status, Status::Warn, "{hub:?}");
    assert!(manifest_missing("no such manifest: docker.io/x:y"));
}

/// An image with no registry is in the local image store or nowhere: a build
/// is the way out, and no registry outage explains it.
#[test]
fn a_local_image_is_looked_up_in_the_local_store() {
    let held = local_image_verdict("m", "my-model:dev", AMD64, Some(true));
    assert_eq!(held.status, Status::Ok);
    assert_eq!(held.id, "image-m");
    let gone = local_image_verdict("m", "my-model:dev", AMD64, Some(false));
    assert_eq!(gone.status, Status::Fail);
    assert_eq!(
        gone.fix.as_deref(),
        Some(
            "build it with `docker build --platform linux/amd64 -t my-model:dev .` in the \
             model's checkout"
        )
    );
    assert_eq!(
        local_image_verdict("m", "my-model:dev", AMD64, None).status,
        Status::Skip
    );
}

/// The tag compose pulls is the one `.env` overrides it with, so that is the
/// one checked.
#[test]
fn an_env_tag_override_is_the_reference_checked() {
    let mut components = Components::default();
    components.ogs.enabled = true;
    let env = format!("{OGS_TAG_ENV_VAR}=bad\n");
    assert_eq!(
        component_images(&components, &env)[0].1,
        format!("{OGS_IMAGE}:bad")
    );

    let model = crate::project::EnabledModel {
        previous: None,
        reads_port: false,
        service_id: "m".into(),
        image: "ghcr.io/chap-models/m".into(),
        image_tag: "sha-1".into(),
        image_digest: None,
        version: "1.0.0".into(),
        channel: None,
        host_port: None,
        bind: None,
        data_dir: "/app/data".into(),
        data_dir_given: false,
        user: "1000:1000".into(),
        user_from: Default::default(),
        platform: Some(AMD64.into()),
        multi_arch: false,
        compose_file: "compose.m.yml".into(),
    };
    let var = crate::compose::tag_env_var("m");
    assert_eq!(
        model_reference("m", &model, ""),
        "ghcr.io/chap-models/m:sha-1"
    );
    assert_eq!(
        model_reference("m", &model, &format!("{var}=sha-2\n")),
        "ghcr.io/chap-models/m:sha-2"
    );
}
