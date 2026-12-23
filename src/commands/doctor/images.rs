//! Checks of the images the deployment pulls and the users they run as.

use super::*;
use crate::compose::is_local_image;
use crate::compose::spec::{host_platform, overlay_platform};
use crate::parallel;
use crate::project::EnabledModel;

/// One enabled model's image, from what `docker manifest inspect` said.
/// `platform` is the one that the overlay runs.
pub fn image_verdict(
    marketplace_id: &str,
    service_id: &str,
    reference: &str,
    platform: &str,
    outcome: &Outcome,
) -> Check {
    let id = format!("image-{service_id}");
    let name = format!("image {service_id}");
    match outcome {
        Outcome::Done {
            ok: true, stdout, ..
        } => match manifest_has(stdout, platform) {
            Some(false) => Check::warn(
                id,
                name,
                format!("{reference} has no {platform} image"),
                format!(
                    "the overlay pins platform: {platform}, so this tag cannot run; \
                     re-resolve it with `chap-devops models enable {marketplace_id}`"
                ),
            ),
            Some(true) => Check::ok(id, name, format!("{reference} ({platform})")),
            None => Check::ok(id, name, format!("{reference} exists")),
        },
        Outcome::TimedOut => Check::skip(
            id,
            name,
            format!(
                "ghcr.io did not answer for {reference} within {}s",
                MANIFEST_TIMEOUT.as_secs()
            ),
        ),
        Outcome::Missing => Check::skip(id, name, "no docker CLI to ask"),
        Outcome::Failed(why) => Check::skip(id, name, why.clone()),
        Outcome::Done { stderr, .. } if stderr.to_ascii_lowercase().contains("experimental") => {
            Check::skip(
                id,
                name,
                "this docker CLI has `docker manifest` behind its experimental flag",
            )
        }
        Outcome::Done { stderr, .. } if !manifest_missing(stderr) => {
            unanswered(id, name, reference, stderr)
        }
        Outcome::Done { stderr, .. } => Check::fail(
            id,
            name,
            format!("{reference} was not found: {}", first_line(stderr)),
            format!("run `chap-devops models enable {marketplace_id}` to resolve the pin again"),
        ),
    }
}

/// One enabled model whose image has no registry: only the local image store
/// can have it. `held` is whether it does, or `None` when there was no docker
/// daemon to ask.
pub fn local_image_verdict(
    service_id: &str,
    reference: &str,
    platform: &str,
    held: Option<bool>,
) -> Check {
    let id = format!("image-{service_id}");
    let name = format!("image {service_id}");
    match held {
        None => Check::skip(id, name, "no docker daemon to ask"),
        Some(true) => Check::ok(
            id,
            name,
            format!("{reference} is in the local image store ({platform})"),
        ),
        Some(false) => Check::fail(
            id,
            name,
            format!("{reference} is not in the local image store for {platform}"),
            build_fix(reference, platform),
        ),
    }
}

/// How to get an image that no registry has.
fn build_fix(reference: &str, platform: &str) -> String {
    format!(
        "build it with `docker build --platform {platform} -t {reference} .` in the model's \
         checkout"
    )
}

/// Whether `docker manifest inspect` said the tag does not exist, as opposed
/// to the registry refusing or failing to answer - a rate limit, a 5xx, an
/// `unauthorized` - which says nothing about the tag.
pub fn manifest_missing(stderr: &str) -> bool {
    let text = stderr.to_ascii_lowercase();
    text.contains("no such manifest")
        || text.contains("manifest unknown")
        || text.contains("not found")
}

/// A registry that answered without saying whether the tag exists: a warning
/// that quotes it, never a "not found" that sends the operator to re-pin.
fn unanswered(id: String, name: String, reference: &str, stderr: &str) -> Check {
    Check::warn(
        id,
        name,
        format!(
            "the registry did not say whether {reference} exists: {}",
            first_line(stderr)
        ),
        "a rate limit or a registry outage reads like this; run `chap-devops doctor` again later",
    )
}

/// Why the image manifests were not looked up, or `None` when they were.
///
/// `--offline` is answered first and on its own: it is the reason the user
/// gave, it holds whether or not this machine has a docker CLI, and a
/// checklist that said "no docker CLI to ask" on a runner without Docker but
/// "--offline" on a laptop with it would report the same run two ways. A
/// missing CLI is the reason only for a run that did go looking, where it is
/// what stopped the lookup; `docker-cli` has failed on its own line by then.
pub fn image_skip_reason(probed: Option<&Probed>, have_cli: bool) -> Option<String> {
    let Some(probed) = probed else {
        return Some("--offline: the registry was not asked".to_string());
    };
    if !have_cli {
        return Some("no docker CLI to ask".to_string());
    }
    probed
        .ghcr
        .as_ref()
        .err()
        .map(|why| format!("ghcr.io is unreachable: {why}"))
}

/// One enabled component's image, from what `docker manifest inspect` said.
///
/// Unlike a model overlay, a component pins no platform: both images are
/// multi-arch, so "the tag exists" is the whole question here.
pub fn component_image_verdict(name: &str, reference: &str, outcome: &Outcome) -> Check {
    let id = format!("image-{name}");
    let check_name = format!("image {name}");
    match outcome {
        Outcome::Done { ok: true, .. } => Check::ok(id, check_name, format!("{reference} exists")),
        Outcome::TimedOut => Check::skip(
            id,
            check_name,
            format!(
                "the registry did not answer for {reference} within {}s",
                MANIFEST_TIMEOUT.as_secs()
            ),
        ),
        Outcome::Missing => Check::skip(id, check_name, "no docker CLI to ask"),
        Outcome::Failed(why) => Check::skip(id, check_name, why.clone()),
        Outcome::Done { stderr, .. } if stderr.to_ascii_lowercase().contains("experimental") => {
            Check::skip(
                id,
                check_name,
                "this docker CLI has `docker manifest` behind its experimental flag",
            )
        }
        Outcome::Done { stderr, .. } if !manifest_missing(stderr) => {
            unanswered(id, check_name, reference, stderr)
        }
        Outcome::Done { stderr, .. } => Check::fail(
            id,
            check_name,
            format!("{reference} was not found: {}", first_line(stderr)),
            format!(
                "check the tag: `{OGS_TAG_ENV_VAR}`, `{S3_TAG_ENV_VAR}` and \
                 `{DHIS2_TAG_ENV_VAR}` in .env pin the component images"
            ),
        ),
    }
}

/// The images the enabled components pull, as `(component, reference)`.
///
/// One image per component: the one whose tag a deployment can move. A
/// component that is several services pulls more than that - `dhis2` brings a
/// PostGIS database and an alpine one-shot beside its web image - but those two
/// references are exact and compiled into this binary, the same on every
/// deployment, so a check on them would spend a registry round trip per
/// `chap-devops doctor` to report a chap-devops bug as the operator's problem, and the
/// `fix` line would name a variable that does not exist. chap-core's own
/// postgres and valkey are left out on the same rule.
///
/// Each tag as compose will read it: the variable in `.env` (`env`) when it
/// sets one, the recorded tag otherwise - the compose files render
/// `${VAR:-recorded}`, so an override there is what actually gets pulled.
pub fn component_images(components: &Components, env: &str) -> Vec<(String, String)> {
    let tag = |var: &str, recorded: &str| {
        crate::dotenv::non_empty(env, var).unwrap_or_else(|| recorded.to_string())
    };
    let mut images = Vec::new();
    if components.ogs.enabled {
        images.push((
            crate::compose::OGS_SERVICE.to_string(),
            format!(
                "{OGS_IMAGE}:{}",
                tag(OGS_TAG_ENV_VAR, &components.ogs.image_tag)
            ),
        ));
    }
    if components.s3.enabled {
        images.push((
            crate::compose::S3_SERVICE.to_string(),
            format!("{S3_IMAGE}:{}", tag(S3_TAG_ENV_VAR, S3_DEFAULT_TAG)),
        ));
    }
    if components.dhis2.enabled {
        images.push((
            crate::compose::DHIS2_SERVICE.to_string(),
            format!(
                "{}:{}",
                components.dhis2.image,
                tag(DHIS2_TAG_ENV_VAR, &components.dhis2.image_tag)
            ),
        ));
    }
    images
}

/// The image reference compose pulls for one model: its tag variable in
/// `.env` when that sets one, the pinned tag and digest otherwise.
pub fn model_reference(id: &str, model: &EnabledModel, env: &str) -> String {
    let tag = crate::dotenv::non_empty(env, &crate::compose::tag_env_var(id))
        .unwrap_or_else(|| model.pinned_tag());
    crate::compose::image_ref(&model.image, &tag)
}

/// This deployment's `.env`, or nothing.
fn env_body(project: &Project) -> String {
    std::fs::read_to_string(project.dir.join(ENV_FILE)).unwrap_or_default()
}

/// One line per enabled model: does the user its overlay runs it as still
/// match what the image declares.
///
/// The one class of breakage `chap-devops sync` cannot see: the recorded user is
/// what the overlay renders from, and an image that runs as root under a
/// `user: 1000:1000` starts fine and then fails on its own binaries - the
/// Rwanda BYM model's `inla.run: Permission denied`, up to its 0.1.1 pin. It
/// is also what a model that has moved the other way looks like, which is why
/// the check compares rather than looks for root. Only a locally pulled
/// image can be asked without a network round trip per model, so a model whose
/// image is not in this machine's image store, for the platform that its
/// overlay runs, is skipped rather than guessed at.
pub(super) fn user_checks(project: &Project, daemon: bool) -> Vec<Check> {
    user_checks_with(project, daemon, &crate::docker::image_config_on)
}

/// What an image declares for a platform: its user and its directory.
type Declared<'a> = &'a dyn Fn(&str, &str) -> Option<(String, String)>;

/// The platform compose runs a model as: the one its overlay names, and the
/// platform of this machine without one.
fn run_platform(model: &EnabledModel) -> &str {
    overlay_platform(model).unwrap_or_else(|| host_platform())
}

/// [`user_checks`] with the daemon injected, so the verdicts can be tested.
fn user_checks_with(project: &Project, have_cli: bool, declared: Declared) -> Vec<Check> {
    let env = env_body(project);
    project
        .state
        .models
        .iter()
        .map(|(id, model)| {
            let reference = model_reference(id, model, &env);
            let platform = run_platform(model);
            let found = have_cli
                .then(|| declared(&reference, platform))
                .flatten()
                .map(|(user, _)| user);
            let asked = have_cli.then_some((reference.as_str(), platform));
            user_check(id, &model.service_id, asked, &model.user, found.as_deref())
        })
        .collect()
}

/// The verdict for one model, given what its image declares.
///
/// `declared` is `None` when the image the overlay pins is not in this
/// machine's image store for the platform that the overlay runs - the usual
/// state before the first `chap-devops up`, and no reason to say anything is
/// wrong. `asked` is the tag and the platform that were asked about, or
/// `None` when there was no docker CLI to ask through.
pub fn user_check(
    id: &str,
    service_id: &str,
    asked: Option<(&str, &str)>,
    recorded: &str,
    declared: Option<&str>,
) -> Check {
    let check_id = format!("user-{service_id}");
    let name = format!("user {service_id}");
    let Some(declared) = declared else {
        let Some((reference, platform)) = asked else {
            return Check::skip(
                check_id,
                name,
                format!("{recorded}; no docker daemon to ask"),
            );
        };
        return Check::skip_with(
            check_id,
            name,
            format!("{recorded}; {reference} is not in the local image store for {platform}"),
            match is_local_image(reference) {
                true => build_fix(reference, platform),
                false => format!(
                    "run `chap-devops docker pull`, or `docker pull --platform {platform} {reference}`"
                ),
            },
        );
    };
    let wanted = crate::compose::resolve::normalize(declared);
    // An account name only the image itself can resolve says nothing about
    // whether the numbers beside it are right.
    if crate::compose::overrides::numeric_pair(&wanted).is_none() {
        return Check::skip(
            check_id,
            name,
            format!("the image runs as `{wanted}`, which only the image can turn into numbers"),
        );
    }
    if crate::compose::resolve::normalize(recorded) == wanted {
        return Check::ok(check_id, name, format!("{recorded}, as the image declares"));
    }
    Check::warn(
        check_id,
        name,
        format!("{recorded}, but the image runs as {wanted}"),
        format!(
            "run `chap-devops models enable {id}` to read the user off the image again, or `chap-devops update`"
        ),
    )
}

/// An enabled model and its marketplace id, as the state lists them.
type Enabled<'a> = (&'a String, &'a EnabledModel);

/// One line per enabled model and component, asked in parallel: each is a
/// registry round trip.
pub(super) fn image_checks(
    project: &Project,
    probed: Option<&Probed>,
    have_cli: bool,
    daemon: bool,
) -> Vec<Check> {
    let env = env_body(project);
    // The name on the line, the exact reference compose pulls, and the model
    // that pulls it.
    let mut images: Vec<(String, String, Option<Enabled>)> = project
        .state
        .models
        .iter()
        .map(|(id, model)| {
            (
                model.service_id.clone(),
                model_reference(id, model, &env),
                Some((id, model)),
            )
        })
        .collect();
    images.extend(
        component_images(&project.state.components, &env)
            .into_iter()
            .map(|(name, reference)| (name, reference, None)),
    );

    let skipped = image_skip_reason(probed, have_cli);
    parallel::map(&images, parallel::AT_ONCE, |(name, reference, model)| {
        if let Some((_, model)) = model
            && is_local_image(reference)
        {
            let platform = run_platform(model);
            let held =
                daemon.then(|| crate::docker::image_config_on(reference, platform).is_some());
            return local_image_verdict(name, reference, platform, held);
        }
        if let Some(reason) = &skipped {
            return Check::skip(
                format!("image-{name}"),
                format!("image {name}"),
                reason.clone(),
            );
        }
        let outcome = run_bounded(
            "docker",
            &["manifest", "inspect", reference],
            MANIFEST_TIMEOUT,
        );
        match model {
            Some((id, model)) => image_verdict(id, name, reference, run_platform(model), &outcome),
            None => component_image_verdict(name, reference, &outcome),
        }
    })
}

#[cfg(test)]
mod tests;
