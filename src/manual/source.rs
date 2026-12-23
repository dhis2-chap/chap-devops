//! What `chap-devops models add` accepts, and what it derives from it.
//!
//! Three forms: a GitHub repository URL, which follows the default branch; an
//! image reference on any registry, which pins exactly; and an image in the
//! local image store, which has no registry host in its name. An image name
//! without a tag or a digest (`chapkit_ghr_model`) is refused rather than
//! guessed at.

use crate::error::Result;

/// The container registry the Chap models are published to, and the one a
/// repository URL is resolved against.
pub const GHCR_HOST: &str = "ghcr.io";
/// Host of the repository URLs `models add` accepts.
pub const GITHUB_HOST: &str = "github.com";

/// A GitHub repository: the owner and the repository name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    pub owner: String,
    pub repo: String,
}

impl Repo {
    /// `<owner>/<repo>`, the path both the API and ghcr use.
    pub fn path(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }

    /// The repository's web URL, as recorded in `models-manual.yaml`.
    pub fn url(&self) -> String {
        format!("https://{GITHUB_HOST}/{}", self.path())
    }

    /// Where the repository's publish workflow pushes its images.
    ///
    /// Every model repository under `chap-models` publishes to
    /// `ghcr.io/<owner>/<repo>`, which is what the marketplace entries point
    /// at too. Image names are lowercase, whatever the repository is called.
    pub fn image(&self) -> String {
        format!("{GHCR_HOST}/{}", self.path().to_lowercase())
    }
}

/// An image reference split into the part that never moves and the pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// Tagless reference, lowercase: `ghcr.io/chap-models/chapkit_ghr_model`.
    pub image: String,
    /// `sha-b1d6c31`, or `@sha256:<64 hex>` for a digest.
    pub tag: String,
}

impl Image {
    /// The reference as docker would be handed it.
    pub fn reference(&self) -> String {
        crate::compose::image_ref(&self.image, &self.tag)
    }
}

/// What the caller named on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A repository: the newest commit of its default branch that has a
    /// published `sha-` build.
    Repo(Repo),
    /// An image reference, pinned exactly as given.
    Image(Image),
    /// An image in the local docker image store only, such as one just
    /// built with `docker build -t my-model:dev .`: no registry to ask and
    /// nothing to pull.
    Local(Image),
}

impl Source {
    /// Parse a repository URL or an image reference.
    pub fn parse(text: &str) -> Result<Source> {
        let text = text.trim();
        if text.is_empty() {
            return Err(anyhow::anyhow!(
                "name a GitHub repository URL, an image reference such as `quay.io/org/model:v1`, or a local image such as `my-model:dev`"
            ));
        }
        if let Some(path) = github_path(text) {
            return parse_repo(text, path).map(Source::Repo);
        }
        if crate::compose::is_local_image(text) {
            return parse_local(text).map(Source::Local);
        }
        parse_image(text).map(Source::Image)
    }

    /// The tagless image this source publishes to.
    pub fn image(&self) -> String {
        match self {
            Source::Repo(repo) => repo.image(),
            Source::Image(image) | Source::Local(image) => image.image.clone(),
        }
    }

    /// The repository URL, for a source that names one.
    pub fn repository(&self) -> Option<String> {
        match self {
            Source::Repo(repo) => Some(repo.url()),
            Source::Image(_) | Source::Local(_) => None,
        }
    }

    /// The id this source is recorded under unless `--id` says otherwise.
    ///
    /// The repository name (or the last path segment of the image), folded to
    /// lowercase with everything outside `[a-z0-9]` written as `_` - the shape
    /// every marketplace id already has.
    pub fn default_id(&self) -> String {
        let last = match self {
            Source::Repo(repo) => repo.repo.clone(),
            Source::Image(image) | Source::Local(image) => image
                .image
                .rsplit('/')
                .next()
                .unwrap_or(&image.image)
                .to_string(),
        };
        snake(&last)
    }

    /// How the entry's summary names where it came from.
    pub fn describe(&self) -> String {
        match self {
            Source::Repo(repo) => repo.url(),
            Source::Image(image) | Source::Local(image) => image.reference(),
        }
    }
}

/// What follows the host of a GitHub URL, or `None` when `text` names no
/// GitHub repository. A host has no case, so `GitHub.com` is the same one.
fn github_path(text: &str) -> Option<&str> {
    if let Some(path) = strip_prefix_any_case(text, "git@github.com:") {
        return Some(path);
    }
    let rest = text.split_once("://").map_or(text, |(_, rest)| rest);
    let rest = strip_prefix_any_case(rest, "www.").unwrap_or(rest);
    let path = strip_prefix_any_case(rest, GITHUB_HOST)?;
    (path.is_empty() || path.starts_with('/')).then_some(path)
}

/// `str::strip_prefix` that takes the prefix in any case.
fn strip_prefix_any_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let start = text.get(..prefix.len())?;
    start
        .eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// The repository in `path`, the part of a GitHub URL after the host.
///
/// A URL copied out of a browser carries more than the two segments
/// (`/tree/main`, `?tab=readme-ov-file`, `#install`); everything after the
/// repository is dropped, because the repository is the whole of what is being
/// named.
fn parse_repo(text: &str, path: &str) -> Result<Repo> {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    let owner = parts.next().unwrap_or_default().to_string();
    let repo = parts
        .next()
        .unwrap_or_default()
        .trim_end_matches(".git")
        .to_string();
    if owner.is_empty() || repo.is_empty() {
        return Err(anyhow::anyhow!(
            "`{text}` names no repository; the form is https://github.com/<owner>/<repo>"
        ));
    }
    Ok(Repo { owner, repo })
}

/// Split a reference into the image and its pin: `:<tag>`, `@sha256:<digest>`
/// or both, as `models info` prints them. Docker pulls a reference with both
/// by the digest, so the digest is then the pin. `None` for no pin at all.
fn split_pin(text: &str) -> Result<Option<Image>> {
    let (name, digest) = match text.split_once('@') {
        Some((name, digest)) => (name, Some(digest.trim())),
        None => (text, None),
    };
    // A colon inside the host's port (`host:5000/x`) is not a tag, so only a
    // colon after the last `/` counts.
    let last_slash = name.rfind('/').map(|i| i + 1).unwrap_or(0);
    let (image, tag) = match name[last_slash..].find(':') {
        Some(i) => (&name[..last_slash + i], Some(&name[last_slash + i + 1..])),
        None => (name, None),
    };
    let tag = match (digest, tag) {
        (Some(digest), _) if !crate::compose::is_digest(digest) => {
            return Err(anyhow::anyhow!(
                "`{digest}` is not a digest; the form is @sha256:<64 hex characters>"
            ));
        }
        (Some(digest), _) => format!("@{digest}"),
        (None, Some("")) => return Err(anyhow::anyhow!("`{text}` ends in an empty tag")),
        (None, Some(tag)) => tag.to_string(),
        (None, None) => return Ok(None),
    };
    Ok(Some(Image {
        image: image.to_lowercase(),
        tag,
    }))
}

/// `<registry host>/<repository>` with a pin, such as
/// `ghcr.io/<owner>/<repo>:<tag>` or `quay.io/<org>/<repo>@sha256:<digest>`.
/// Only a reference with a registry host gets here; one without is local.
fn parse_image(text: &str) -> Result<Image> {
    split_pin(text)?.ok_or_else(|| {
        anyhow::anyhow!(
            "`{text}` names no tag, so there is nothing to pin; \
             add `:<tag>` or `@sha256:<digest>`"
        )
    })
}

/// `my-model:dev`, `org/my-model:dev` or the same `@sha256:...`: an image
/// with no registry host, which only the local image store can have.
fn parse_local(text: &str) -> Result<Image> {
    split_pin(text)?.ok_or_else(|| {
        anyhow::anyhow!(
            "`{text}` names no tag, so there is nothing to pin; build it with a tag \
             (`docker build -t {text}:dev .`) and add `{text}:dev`"
        )
    })
}

/// `GHRmodel-chapkit` -> `ghrmodel_chapkit`: the shape of a marketplace id.
pub fn snake(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_string()
}

/// The compose service name an id gets unless `--service-id` says otherwise:
/// the id with its underscores written as hyphens, as the marketplace does.
pub fn default_service_id(id: &str) -> String {
    id.replace('_', "-")
}

/// Whether `id` is usable as a key in `.chap-devops/models-manual.yaml`.
///
/// The same alphabet the marketplace uses, because the id names a volume
/// (`ck_<id>_data`) and an environment variable (`<ID>_IMAGE_TAG`).
pub fn check_id(id: &str) -> Result<()> {
    if id.is_empty() {
        return Err(anyhow::anyhow!("the id is empty"));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(anyhow::anyhow!(
            "`{id}` is not a usable id; use lowercase letters, digits and underscores"
        ));
    }
    check_not_baseline(id, "--id")
}

/// The models built into chap-core: the first three since v2.5.0,
/// `seasonal_shift_persistence` since v2.7.0, and the last two on `master`.
/// chap-core refuses to store a template from a service whose id is one of
/// these.
pub const BASELINE_IDS: &[&str] = &[
    "persistence",
    "global_median",
    "seasonal_median",
    "seasonal_shift_persistence",
    "recent_mean",
    "seasonal_shift_recent_mean",
];

/// The error for a name chap-core keeps for a model of its own, or `Ok`.
/// `option` is the option that gives another name.
fn check_not_baseline(name: &str, option: &str) -> Result<()> {
    if BASELINE_IDS.contains(&name) {
        return Err(anyhow::anyhow!(
            "`{name}` is the name of a model built into chap-core, which refuses a service of \
             that name; pass `{option} <another>`"
        ));
    }
    Ok(())
}

/// Names a model's service id must not take: the services chap-core and the
/// components run as, which a model of that name would be merged into, and
/// the stems of the compose files chap-devops writes besides the overlays
/// (`compose.chap-devops.yml`, `compose.marketplace.yml`), which an overlay of that
/// name would be written over. A test holds this to the templates.
pub const RESERVED_SERVICE_IDS: &[&str] = &[
    "chap",
    "worker",
    "worker-init",
    "redis",
    "postgres",
    "ogs",
    "s3",
    "s3-init",
    "dhis2",
    "dhis2-db",
    "dhis2-dump",
    "dhis2-prep",
    "chap-devops",
    "marketplace",
];

/// The error for a service id chap-devops keeps for itself, or `Ok`.
pub fn check_not_reserved(service_id: &str) -> Result<()> {
    if RESERVED_SERVICE_IDS.contains(&service_id) {
        return Err(anyhow::anyhow!(
            "`{service_id}` is a name chap-devops uses for its own services and files; pass \
             `--service-id <another>`, or edit `service_id:` in `.chap-devops/models-manual.yaml`"
        ));
    }
    Ok(())
}

/// Whether `service_id` is usable as a compose service and DNS name.
pub fn check_service_id(service_id: &str) -> Result<()> {
    if service_id.is_empty() {
        return Err(anyhow::anyhow!("the service id is empty"));
    }
    check_not_reserved(service_id)?;
    check_not_baseline(service_id, "--service-id")?;
    let first = service_id.chars().next().unwrap_or('-');
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return Err(anyhow::anyhow!(
            "`{service_id}` is not a usable service id; it must start with a letter or a digit"
        ));
    }
    if !service_id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(anyhow::anyhow!(
            "`{service_id}` is not a usable service id; use lowercase letters, digits and hyphens"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
