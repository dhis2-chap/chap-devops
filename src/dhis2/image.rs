//! A DHIS2 image that is older than the database it starts on.
//!
//! DHIS2 refuses a database that has a migration it does not know, and Tomcat
//! keeps running, so the container looks like one that is still starting. The
//! log of DHIS2 names each migration.

use super::dhis_version_parts;
use crate::components::{DHIS2_TAG_ENV_VAR, dhis2_minor, dhis2_version_number};
use crate::project::{ENV_FILE, Project};

/// How much of the DHIS2 log is read. The stack traces around the lines that
/// matter are some hundred lines each.
pub const LOG_TAIL: usize = 5000;

/// What Flyway writes before each migration the image does not know.
const UNKNOWN_MIGRATION: &str = "Detected applied migration not resolved locally: ";

/// The DHIS2 image tag in force: the one `.env` sets, which compose reads
/// last, or else the recorded one.
pub fn tag(project: &Project) -> String {
    tag_in_env(project).unwrap_or_else(|| project.state.components.dhis2.image_tag.clone())
}

fn tag_in_env(project: &Project) -> Option<String> {
    let body = std::fs::read_to_string(project.dir.join(ENV_FILE)).ok()?;
    crate::dotenv::non_empty(&body, DHIS2_TAG_ENV_VAR).map(|tag| tag.to_string())
}

/// Whether DHIS2 publishes new builds under this tag. A version does get them,
/// also one of four numbers such as `2.42.7.1`. Only a tag with a build time,
/// such as `42.7.1-20261211T150435Z`, stays the same image.
pub fn is_moving_tag(tag: &str) -> bool {
    let build = tag.rsplit_once('-').map_or("", |(_, build)| build);
    let is_time = build.len() == 16
        && build.char_indices().all(|(at, c)| match at {
            8 => c == 'T',
            15 => c == 'Z',
            _ => c.is_ascii_digit(),
        });
    !is_time
}

/// `2.42.52` as numbers; `None` for a tag such as `master`.
fn numbers(version: &str) -> Option<Vec<u64>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

/// The newest migration in the database that the image does not know, from
/// the log of DHIS2.
pub fn unknown_migration(logs: &str) -> Option<String> {
    logs.lines()
        .filter_map(|line| line.split_once(UNKNOWN_MIGRATION))
        .map(|(_, version)| version.trim().trim_end_matches('.').to_string())
        .filter(|version| numbers(version).is_some())
        .max_by_key(|version| numbers(version))
}

/// The warning for an image older than the database, with the way out.
pub fn older_than_database(project: &Project, migration: &str) -> String {
    let tag = tag(project);
    let minor = dhis2_minor(migration);
    // A new build of the same tag is enough when the tag follows the version
    // of the database: `2.42` or `42`, or a tag with no version such as
    // `master`.
    let follows = dhis2_version_number(&tag).is_none()
        || (dhis2_minor(&tag) == minor && dhis_version_parts(&tag).len() == 1);
    let way_out = if follows {
        format!("run `chap-devops up --pull` to get the newest build of `{tag}`")
    } else if tag_in_env(project).is_some() {
        format!("set `{DHIS2_TAG_ENV_VAR}={minor}` in `.env`, then run `chap-devops up --pull`")
    } else {
        format!(
            "run `chap-devops components enable dhis2 --tag {minor}`, then `chap-devops up --pull`"
        )
    };
    format!(
        "the DHIS2 image `{tag}` on this machine is older than the database, which has migration \
         {migration}, so DHIS2 does not start; {way_out}"
    )
}

#[cfg(test)]
mod tests;
