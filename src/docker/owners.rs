//! The volumes of a service that its user cannot write to, and the change of
//! their owner.
//!
//! A new image can run as another user than the one before it. Docker sets the
//! owner of a named volume once, from the image that first used it, so the
//! volume then belongs to the old user and every write fails.

use super::{compose_capture, compose_output};
use crate::error::Result;
use crate::project::Project;

/// Prints `uid:gid` of the user it runs as, then each directory in its
/// arguments that this user cannot write to.
const CHECK: &str = r#"echo "$(id -u):$(id -g)"; for d in "$@"; do [ -w "$d" ] || echo "$d"; done"#;

/// The image of a service, and the named volumes it mounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mounts {
    /// `None` for a service without an `image`.
    pub image: Option<String>,
    /// Whether compose builds the image from a Dockerfile.
    pub built: bool,
    /// The key of each named volume, and where the service mounts it. A folder
    /// of the host is not in the list: its owner is not ours to change.
    pub volumes: Vec<(String, String)>,
}

/// What [`CHECK`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unwritable {
    /// `uid:gid` of the service.
    pub user: String,
    pub dirs: Vec<String>,
}

/// The image and the writable named volumes of `service`, or `None` when
/// docker could not be asked or the deployment has no such service.
pub fn service_mounts(project: &Project, service: &str) -> Option<Mounts> {
    parse_mounts(
        &compose_capture(project, &["config", "--format", "json"])?,
        service,
    )
}

/// [`service_mounts`] from the document that compose prints.
pub fn parse_mounts(text: &str, service: &str) -> Option<Mounts> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let service = value.get("services")?.get(service)?;
    let text = |value: &serde_json::Value, key: &str| {
        value.get(key).and_then(|v| v.as_str()).map(str::to_string)
    };
    let volumes = service
        .get("volumes")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter(|v| v.get("type").and_then(|t| t.as_str()) == Some("volume"))
        .filter(|v| v.get("read_only").and_then(|r| r.as_bool()) != Some(true))
        .filter_map(|v| Some((text(v, "source")?, text(v, "target")?)))
        .collect();
    Some(Mounts {
        image: text(service, "image"),
        built: service.get("build").is_some(),
        volumes,
    })
}

/// Which of `dirs` the user of `service` cannot write to. `None` when the
/// container for the question did not run.
pub fn unwritable(project: &Project, service: &str, dirs: &[String]) -> Option<Unwritable> {
    let mut args = one_off(&["--entrypoint", "sh", service, "-c", CHECK, "sh"]);
    args.extend(dirs.iter().cloned());
    match compose_output(project, &args) {
        Ok((0, stdout, _)) => parse_unwritable(&stdout),
        _ => None,
    }
}

/// The first line of [`CHECK`] is the user, the others are directories.
pub fn parse_unwritable(stdout: &str) -> Option<Unwritable> {
    let mut lines = stdout.lines().map(str::trim).filter(|l| !l.is_empty());
    let user = lines.next()?;
    let (uid, gid) = user.split_once(':')?;
    if uid.parse::<u32>().is_err() || gid.parse::<u32>().is_err() {
        return None;
    }
    Some(Unwritable {
        user: user.to_string(),
        dirs: lines.map(str::to_string).collect(),
    })
}

/// Give everything in the directories of `found` to its user.
///
/// The contents before the directory (`-depth`), so a run that stops part-way
/// leaves the directory unwritable, and the next check finds it again.
pub fn give(project: &Project, service: &str, found: &Unwritable) -> Result<()> {
    let mut args = one_off(&[
        "--user",
        "0:0",
        "--cap-add",
        "CHOWN",
        "--cap-add",
        "DAC_READ_SEARCH",
        "--entrypoint",
        "find",
        service,
    ]);
    args.extend(found.dirs.iter().cloned());
    args.extend(["-xdev", "-depth", "-exec", "chown", "-h"].map(str::to_string));
    args.extend([found.user.clone(), "{}".to_string(), "+".to_string()]);
    let (code, _, stderr) = compose_output(project, &args)?;
    if code != 0 {
        return Err(anyhow::anyhow!(
            "exit {code}: {}",
            stderr
                .lines()
                .rfind(|l| !l.trim().is_empty())
                .unwrap_or("no reason given")
        ));
    }
    Ok(())
}

/// `docker compose run` of a container that goes away and starts nothing else.
fn one_off(rest: &[&str]) -> Vec<String> {
    ["run", "--rm", "--no-deps", "-T"]
        .iter()
        .chain(rest)
        .map(|arg| arg.to_string())
        .collect()
}

#[cfg(test)]
mod tests;
