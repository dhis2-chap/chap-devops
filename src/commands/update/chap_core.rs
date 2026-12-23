//! chap-core's own pin: the release lookup, `--chap-tag`, the move backwards
//! and the fetch of the compose file the new tag publishes.

use crate::chapcore;
use crate::commands::Ctx;
use crate::compose::sync::{EnvTag, set_env_chap_tag};
use crate::error::Result;
use crate::output::Out;
use crate::project::{CHAP_TAG_ENV_VAR, ComposeSource, Project, cached_compose_file};
use serde::Serialize;

/// chap-core's own before and after.
#[derive(Debug, Clone, Serialize)]
pub struct ChapCoreUpdate {
    pub old_tag: String,
    pub new_tag: String,
    pub changed: bool,
    /// Whether the old tag is one that can point at a different image
    /// tomorrow, so the pull refreshes the images even when nothing moves.
    pub moving: bool,
    /// The newest release GitHub reports, when it was looked up at all.
    pub latest_release: Option<String>,
    /// Where `compose.yml` is rendered from after this run.
    pub compose_source: ComposeSource,
    /// The tag `--chap-tag` asked for, when this run was given one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested: Option<String>,
    /// The git ref whose `compose.ghcr.yml` goes with [`new_tag`]: the tag
    /// itself for a release or a branch, the newest release for `latest`
    /// (which is the release that publishes it), and `None` when there is
    /// nothing to fetch or nothing that could be resolved. Set without a move
    /// too, for a deployment that still has the file built into this binary or
    /// the one that a moving tag had before.
    ///
    /// [`new_tag`]: ChapCoreUpdate::new_tag
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compose_ref: Option<String>,
    /// Whether this move can run an older schema against a database a newer
    /// chap-core has already migrated.
    pub backwards: bool,
}

impl ChapCoreUpdate {
    /// Whether the pin stays and the compose file of its tag comes.
    pub fn brings_only_the_file(&self) -> bool {
        !self.changed && self.compose_ref.is_some()
    }
}

/// Ask GitHub for the newest chap-core release, when its answer can matter.
///
/// The lookup is skipped for a moving tag nobody asked to pin and for a tag
/// that is not a version at all, so the unauthenticated rate limit is spent
/// only when there is a decision to make. A deployment on `latest` asks too:
/// the newest release is where its compose file comes from. A failed lookup is a warning, not a failure: a
/// marketplace update is still an update.
pub(super) fn lookup_latest(
    project: &Project,
    pin: bool,
    requested: Option<&str>,
    dry_run: bool,
    timeout: std::time::Duration,
    warnings: &mut Vec<String>,
) -> Option<String> {
    let current = project.state.chap_image_tag.as_str();
    let for_the_file = current == chapcore::LATEST_TAG
        && !matches!(
            project.state.chap_compose_source,
            ComposeSource::Checkout { .. }
        );
    if !needs_release_lookup(current, pin || for_the_file, requested) {
        return None;
    }
    match chapcore::latest_release(timeout) {
        Ok(tag) => Some(tag),
        Err(err) => {
            warnings.push(lookup_failed(
                &format!("{err:#}"),
                current,
                requested,
                dry_run,
            ));
            None
        }
    }
}

/// Whether `compose.yml` can come from another file than the one of the tag
/// that this deployment runs: the copy built into this binary, or, on a moving
/// tag, the file that the tag had on an earlier day. `latest` is the newest
/// release, so there the tag of the file answers.
fn file_can_be_old(project: &Project, latest: Option<&str>) -> bool {
    let current = project.state.chap_image_tag.as_str();
    match &project.state.chap_compose_source {
        ComposeSource::Embedded => true,
        ComposeSource::Checkout { .. } => false,
        ComposeSource::Fetched { tag, .. } if current == chapcore::LATEST_TAG => {
            latest.is_some_and(|latest| latest != tag)
        }
        ComposeSource::Fetched { .. } => chapcore::is_moving_tag(current),
    }
}

/// Bring the compose file that belongs to the moving tag of this deployment,
/// before a command that pulls the images of the tag.
///
/// The image and the file of a tag belong together: a new image can need a
/// volume that only the new file has, and chap-core then does not start.
/// Changes the state only; the caller renders the files. `true` when a new
/// file came.
pub(crate) fn refresh_moving_file(
    project: &mut Project,
    offline: bool,
    timeout: std::time::Duration,
) -> Result<bool> {
    let has_chap_core = project
        .state
        .components
        .is_enabled(crate::components::Component::ChapCore);
    if offline || !has_chap_core || !chapcore::is_moving_tag(&project.state.chap_image_tag) {
        return Ok(false);
    }
    let mut warnings = Vec::new();
    let latest = lookup_latest(project, false, None, false, timeout, &mut warnings);
    let mut core = plan_chap_core(project, latest, false, None);
    warnings.extend(leave_out_same_file(project, &mut core, timeout));
    if core.brings_only_the_file() {
        apply_chap_core(project, &mut core, timeout, &mut warnings)?;
    }
    for warning in &warnings {
        crate::output::warn(warning);
    }
    Ok(core.brings_only_the_file())
}

/// Take the compose file out of the plan when it would change nothing.
///
/// A branch has one file name for all its days, so only its content says
/// whether it moved. A cached copy that the operator edited is followed as it
/// is, so an update that was not told to move does not replace it.
pub(super) fn leave_out_same_file(
    project: &Project,
    update: &mut ChapCoreUpdate,
    timeout: std::time::Duration,
) -> Option<String> {
    let ComposeSource::Fetched { sha256, .. } = &project.state.chap_compose_source else {
        return None;
    };
    let reference = update
        .compose_ref
        .clone()
        .filter(|_| update.brings_only_the_file())?;
    let same = |body: &str| chapcore::sha256_hex(body.as_bytes()) == *sha256;
    let edited = project
        .cached_compose_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .is_some_and(|body| !same(&body));
    let fetched = match edited {
        true => None,
        false => Some(chapcore::fetch_compose(&reference, timeout)),
    };
    match fetched {
        Some(Ok(body)) if !same(&body) => return None,
        Some(Err(err)) => {
            update.compose_ref = None;
            return Some(fetch_failed(&reference, &err, false));
        }
        _ => update.compose_ref = None,
    }
    None
}

/// The warning for a compose file that did not arrive.
fn fetch_failed(reference: &str, err: &anyhow::Error, pin_moves: bool) -> String {
    format!(
        "could not fetch chap-core's compose.ghcr.yml at {reference} ({err:#}); {}compose.yml \
         keeps the layout it has",
        match pin_moves {
            true => "the image pin moves but ",
            false => "",
        }
    )
}

/// What a failed release lookup says about the pin.
///
/// Without `--chap-tag` the pin stays where it is. With `--chap-tag latest`
/// the pin still moves, because the operator named the tag; only the compose
/// file that goes with it cannot be found.
pub fn lookup_failed(err: &str, current: &str, requested: Option<&str>, dry_run: bool) -> String {
    match requested {
        Some(tag) => format!(
            "could not resolve the newest chap-core release ({err}); the pin {} to `{tag}`, \
             and compose.yml keeps the layout it has",
            if dry_run { "would move" } else { "moves" }
        ),
        None => format!(
            "could not resolve the newest chap-core release ({err}); \
             the chap-core pin stays at `{current}`{}",
            // The file of `latest` is the one of the release nobody could name.
            match current == chapcore::LATEST_TAG {
                true => ", and compose.yml keeps the layout it has",
                false => "",
            }
        ),
    }
}

/// Whether the newest release can change what this run does. `pin` is whether
/// a moving tag needs it.
///
/// A run given `--chap-tag` has been told where to go, so the only reason
/// left to ask is `latest`: the deployment follows that moving tag, and the
/// compose file that goes with it is the one the newest release publishes.
pub fn needs_release_lookup(current: &str, pin: bool, requested: Option<&str>) -> bool {
    if let Some(tag) = requested {
        // A tag that is already the pin moves nothing and fetches nothing.
        return tag == chapcore::LATEST_TAG && tag != current;
    }
    if chapcore::is_moving_tag(current) {
        return pin;
    }
    chapcore::release_version(current).is_some()
}

/// The git ref whose `compose.ghcr.yml` goes with an image tag.
///
/// A release tag and a branch name are both refs of the repository, so the
/// file is fetched at the tag itself. `latest` is not a ref at all - it is an
/// image tag the newest release publishes - so the file comes from that
/// release, and a run that could not resolve it has no ref to fetch.
pub fn compose_ref(tag: &str, latest: Option<&str>) -> Option<String> {
    if tag == chapcore::LATEST_TAG {
        return latest.map(str::to_string);
    }
    Some(tag.to_string())
}

/// Work out what happens to the chap-core pin, without changing anything.
///
/// `requested` is `--chap-tag`, and it decides on its own: the operator said
/// where this deployment goes. Without it, a release pin moves to a newer
/// release and a moving tag stays put unless `pin` says to convert it,
/// because following `latest` is a choice the operator made and `update`
/// re-pulls it either way. A tag that is neither (a `sha-` build, say) is not
/// ours to move.
pub(super) fn plan_chap_core(
    project: &Project,
    latest: Option<String>,
    pin: bool,
    requested: Option<&str>,
) -> ChapCoreUpdate {
    let current = project.state.chap_image_tag.clone();
    let moving = chapcore::is_moving_tag(&current);
    let new_tag = match requested {
        Some(tag) => tag.to_string(),
        None => match (&latest, moving) {
            (Some(release), true) if pin => release.clone(),
            (Some(release), false) if chapcore::is_newer(release, &current) => release.clone(),
            _ => current.clone(),
        },
    };
    let changed = new_tag != current;
    // `latest` is the newest release under another name, so a pin to that
    // release is the same image and not a move backwards.
    let same_release = current == chapcore::LATEST_TAG && latest.as_deref() == Some(&new_tag);
    // A plain update also brings the file of the tag to a deployment that can
    // have another one. A `sha-` build is no ref to fetch it at.
    let own_file = requested.is_none()
        && file_can_be_old(project, latest.as_deref())
        && chapcore::tag_kind(&new_tag) != chapcore::TagKind::Other;
    ChapCoreUpdate {
        changed,
        backwards: changed && !same_release && chapcore::is_backwards(&current, &new_tag),
        compose_ref: (changed || own_file)
            .then(|| compose_ref(&new_tag, latest.as_deref()))
            .flatten(),
        old_tag: current,
        new_tag,
        moving,
        latest_release: latest,
        compose_source: project.state.chap_compose_source.clone(),
        requested: requested.map(str::to_string),
    }
}

/// Check the tag `--chap-tag` was given, and hand it back as it will be
/// recorded.
///
/// A release tag has to be one chap-core has actually released, because a tag
/// nobody published is a deployment that will not start; a moving tag is one
/// of the three by definition; anything else is taken as an exact pin (see
/// [`exact_pin_warning`] for the note that goes with it). A lookup that could not be
/// made - `--offline`, a rate limit, a network that is not there - is a
/// warning and the tag as typed: not being able to check is not the same as
/// having checked.
pub fn check_chap_tag(
    tag: &str,
    offline: bool,
    timeout: std::time::Duration,
    warnings: &mut Vec<String>,
) -> Result<String> {
    if tag.is_empty() {
        return Err(anyhow::anyhow!(
            "--chap-tag needs a tag: a release such as `v2.3.1`, or `latest` or `master`"
        ));
    }
    match chapcore::tag_kind(tag) {
        chapcore::TagKind::Moving | chapcore::TagKind::Other => {}
        chapcore::TagKind::Release => {
            if offline {
                warnings.push(format!(
                    "--offline: whether chap-core has released {tag} cannot be looked up; the tag \
                     is taken as given"
                ));
            } else {
                match chapcore::release_exists(tag, timeout) {
                    Ok(true) => {}
                    Ok(false) => {
                        return Err(anyhow::anyhow!(
                            "chap-core has no release {tag}; run `chap-devops update --list-tags` to see \
                             the tags this deployment can move to"
                        ));
                    }
                    Err(err) => warnings.push(format!(
                        "whether chap-core has released {tag} cannot be looked up ({err:#}); the \
                         tag is taken as given"
                    )),
                }
            }
        }
    }
    Ok(tag.to_string())
}

/// The note for a `--chap-tag` that is neither a release nor a moving tag.
///
/// It is given only once the pin moves (or would move, in a dry run), so it
/// never stands next to an error that says nothing was changed.
pub fn exact_pin_warning(tag: &str, dry_run: bool) -> String {
    format!(
        "{tag} is neither a chap-core release nor a moving tag, so it {} as an exact pin \
         and `chap-devops update` will never move it",
        if dry_run {
            "would be recorded"
        } else {
            "is recorded"
        }
    )
}

/// The two images a chap-core tag has to name on ghcr: the API and the
/// worker, as `(image, repository)`.
pub const CHAP_IMAGES: &[(&str, &str)] = &[
    ("chap-core", "dhis2-chap/chap-core"),
    ("chap-worker", "dhis2-chap/chap-worker"),
];

/// Check that ghcr has both chap-core images for `tag`, before the pin moves.
///
/// A tag can be there for one image and not for the other: ghcr has a
/// `chap-core:dev` and no `chap-worker:dev`. The pull would then fail after the
/// pin moved, so this asks ghcr first, in the dry run too. A lookup that
/// could not be made is a warning and the tag as typed.
pub fn check_chap_images(
    tag: &str,
    ghcr: &str,
    timeout: std::time::Duration,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let mut missing = Vec::new();
    for (image, repository) in CHAP_IMAGES {
        let found = crate::manual::ghcr::Client::anonymous(ghcr, repository, timeout)
            .and_then(|client| client.tag_exists(tag));
        match found {
            Ok(true) => {}
            Ok(false) => missing.push(format!("{image}:{tag}")),
            Err(err) => {
                warnings.push(format!(
                    "whether ghcr.io has {image}:{tag} cannot be looked up ({err:#}); the tag \
                     is taken as given"
                ));
                return Ok(());
            }
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    Err(anyhow::anyhow!(
        "ghcr.io has no image {}, so the pull would fail; nothing was changed; pick another \
         tag, for example a release from `chap-devops update --list-tags`",
        missing.join(" and ")
    ))
}

/// What a failed pull says when this run had just moved chap-core's pin.
///
/// The pin is recorded before the pull, so a deployment whose images would not
/// come down is pointed at a tag it cannot run. Naming the way back is the
/// difference between that and a directory an operator has to repair by hand.
pub fn pull_failed_after_switch(old: &str, new: &str) -> String {
    format!(
        "the pull failed after the pins moved; chap-core is now pinned to {new}, and \
         `chap-devops update --chap-tag {old} --yes` puts it back"
    )
}

/// What a move backwards is warned about, before it is made.
///
/// It says the risk and the one command that makes it recoverable, and
/// nothing about chap-core's migrations: which release migrated what is not
/// something this CLI knows, and a confident sentence about it would be an
/// invention.
pub fn backwards_warning(old: &str, new: &str) -> String {
    format!(
        "moving chap-core from {old} to {new} does not move its database back, so {new} can fail \
         to start or to read its data; to go back with the data, run `chap-devops backup restore` \
         with a backup from before the move to {old}"
    )
}

/// Get a yes for a move backwards, or refuse to make it.
///
/// `--yes` is how a script says it meant it. A run nobody is watching -
/// `--json`, or no terminal on stdin - refuses rather than assume, the way
/// `chap-devops down --volumes` does with the volumes it is about to destroy.
pub(super) fn confirm_backwards(ctx: &Ctx, chap_core: &ChapCoreUpdate) -> Result<()> {
    use std::io::{BufRead, IsTerminal, Write};

    let how = match chap_core.requested {
        Some(_) => format!(
            "run `chap-devops update --chap-tag {} --yes` to confirm it",
            chap_core.new_tag
        ),
        None => "run `chap-devops update --pin-chap-core --yes` to confirm it".to_string(),
    };
    if ctx.out.json {
        return Err(anyhow::anyhow!(
            "moving chap-core backwards needs an answer and --json has nobody to ask; {how}"
        ));
    }
    if !std::io::stdin().is_terminal() {
        return Err(anyhow::anyhow!(
            "moving chap-core backwards needs an answer and this is not a terminal; {how}"
        ));
    }
    eprint!(
        "\nmove chap-core from {} to {}? [y/N] ",
        chap_core.old_tag, chap_core.new_tag
    );
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|e| anyhow::anyhow!("reading the answer: {e}"))?;
    if matches!(answer.trim(), "y" | "Y" | "yes" | "Yes") {
        return Ok(());
    }
    Err(anyhow::anyhow!(
        "cancelled; nothing was fetched, written or pulled"
    ))
}

/// Move the chap-core pin: cache the compose file the new tag publishes,
/// rewrite the `.env` line and record the new tag. Without a move, only the
/// compose file is cached.
///
/// A compose file that cannot be fetched is a warning, not a failure: the pin
/// itself is what the operator asked to move, and `compose.yml` keeps the
/// layout it has until the next successful fetch.
pub(super) fn apply_chap_core(
    project: &mut Project,
    update: &mut ChapCoreUpdate,
    timeout: std::time::Duration,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let tag = update.new_tag.clone();
    match update.compose_ref.clone() {
        // A `--chap-tag` run without a ref is `latest` after a failed release
        // lookup, and that lookup has already said so.
        None if update.requested.is_some() => {}
        None => warnings.push(format!(
            "there is no chap-core ref to fetch compose.ghcr.yml from for {tag}; the image pin \
             moves but compose.yml keeps the layout it has"
        )),
        Some(reference) => match chapcore::fetch_compose(&reference, timeout) {
            Ok(body) => {
                let chap_devops = project.chap_devops_dir();
                std::fs::create_dir_all(&chap_devops)
                    .map_err(|e| anyhow::anyhow!("creating {}: {e}", chap_devops.display()))?;
                let path = chap_devops.join(cached_compose_file(&reference));
                std::fs::write(&path, &body)
                    .map_err(|e| anyhow::anyhow!("writing {}: {e}", path.display()))?;
                let source = ComposeSource::Fetched {
                    url: chapcore::compose_url(&reference),
                    tag: reference.clone(),
                    sha256: chapcore::sha256_hex(body.as_bytes()),
                };
                project.state.chap_compose_source = source.clone();
                update.compose_source = source;
            }
            Err(err) => {
                warnings.push(fetch_failed(&reference, &err, update.changed));
                if !update.changed {
                    update.compose_ref = None;
                }
            }
        },
    }
    if !update.changed {
        return Ok(());
    }

    // The tag has to reach .env as well, or compose still substitutes the old
    // value. Only the line this project wrote is touched.
    match set_env_chap_tag(&project.dir, &update.old_tag, &tag)? {
        EnvTag::Updated | EnvTag::NoFile => {}
        EnvTag::Commented => warnings.push(format!(
            ".env has {CHAP_TAG_ENV_VAR} commented out, so Chap still follows the compose \
             default; set `{CHAP_TAG_ENV_VAR}={tag}` there to run the pin this update recorded"
        )),
        EnvTag::Foreign(value) => warnings.push(format!(
            ".env pins {CHAP_TAG_ENV_VAR}={value}, which is yours, not ours; it is left alone, so \
             Chap keeps running {value} rather than {tag}"
        )),
        EnvTag::Absent => warnings.push(format!(
            ".env does not mention {CHAP_TAG_ENV_VAR}, so Chap follows the compose default; \
             add `{CHAP_TAG_ENV_VAR}={tag}` there to run the pin this update recorded"
        )),
    }

    project.state.chap_image_tag = tag;
    Ok(())
}

/// The chap-core row of the list, in the same shape as a model's.
pub fn chap_core_line(c: &ChapCoreUpdate) -> String {
    let line = pin_line(c);
    match c.brings_only_the_file() {
        true => format!("{line}  (compose.ghcr.yml too)"),
        false => line,
    }
}

fn pin_line(c: &ChapCoreUpdate) -> String {
    if c.changed {
        // The plan is printed before the fetch, so the note says what this
        // run is going to fetch: a compose file at another ref than the one
        // the deployment has. `latest` after the release it points at keeps
        // the file it has, and a branch brings its own.
        let brings_new = match (&c.compose_ref, &c.compose_source) {
            (None, _) => false,
            (Some(reference), ComposeSource::Fetched { tag, .. }) => reference != tag,
            (Some(_), _) => true,
        };
        let compose = if brings_new {
            "  (compose.ghcr.yml too)"
        } else {
            ""
        };
        return format!("chap-core  {} -> {}{compose}", c.old_tag, c.new_tag);
    }
    // `--chap-tag` naming the tag this deployment already runs: nothing to
    // switch, and saying so is the whole answer the run owes.
    if c.requested.is_some() {
        return format!(
            "chap-core  {}  already the pin, nothing to switch",
            c.old_tag
        );
    }
    if c.moving {
        return format!(
            "chap-core  {}  moving tag, re-pulled; pin it with `chap-devops update --pin-chap-core`",
            c.old_tag
        );
    }
    match &c.latest_release {
        Some(release) if release == &c.old_tag => {
            format!("chap-core  {}  unchanged, the newest release", c.old_tag)
        }
        Some(release) => format!(
            "chap-core  {}  unchanged (newest release: {release})",
            c.old_tag
        ),
        None => format!("chap-core  {}  unchanged", c.old_tag),
    }
}

/// The chap-core row, with the new tag coloured the way a model row's is.
pub(super) fn chap_core_cell(out: &Out, change: &ChapCoreUpdate, width: usize) -> String {
    let line = super::report::pad_name(chap_core_line(change), "chap-core", width);
    if !change.changed {
        return out.dim(&line);
    }
    match line.rsplit_once(" -> ") {
        Some((head, tail)) => format!("{} -> {}", out.dim(head), out.ok(tail)),
        None => out.ok(&line),
    }
}
