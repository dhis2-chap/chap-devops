//! The deployments chap-devops has written on this machine, by compose project.
//!
//! A compose project name ends in random characters
//! ([`crate::project::new_compose_project_name`]), so a volume docker holds
//! cannot be traced back to the directory that made it. `chap-devops cleanup` needs
//! exactly that to tell the data of a deployment that was deleted from the
//! data of one that is only down, so every save of a project records its
//! name and directory here, in `<data dir>/deployments.yaml`.
//!
//! Best-effort throughout: a record that could not be written only means
//! `chap-devops cleanup` leaves that deployment's volumes alone, which is the safe
//! way to be wrong.

use crate::project::Project;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The file the record lives in.
pub fn file() -> PathBuf {
    crate::paths::data_dir().join("deployments.yaml")
}

/// Every recorded deployment: compose project name to directory. Empty when
/// nothing was recorded or the file cannot be read.
pub fn load() -> BTreeMap<String, PathBuf> {
    load_from(&file())
}

/// The file with the other directories that used a recorded name.
fn others_file() -> PathBuf {
    crate::paths::data_dir().join("deployments-shared.yaml")
}

fn load_from<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| yaml_serde::from_str(&text).ok())
        .unwrap_or_default()
}

/// Record the deployment in `project`, unless it is recorded already.
///
/// Unit tests save projects in temporary directories by the hundred, and none
/// of them may touch the record of the machine they run on.
pub fn record(project: &Project) {
    if cfg!(test) {
        return;
    }
    let Some(name) = project.compose_project_name() else {
        return;
    };
    let dir = std::path::absolute(&project.dir).unwrap_or_else(|_| project.dir.clone());
    let path = file();
    let _lock = locked();
    let mut known: BTreeMap<String, PathBuf> = load_from(&path);
    if known.get(&name) == Some(&dir) {
        return;
    }
    // Without the record of the directory that goes, its data has no protection,
    // so the record then stays as it is.
    if let Some(before) = known.insert(name.clone(), dir)
        && let Err(err) = add_other(&name, &before)
    {
        crate::output::verbose(&format!("could not record this deployment: {err:#}"));
        return;
    }
    // Best effort: the record only helps `top` and `cleanup` find the
    // deployment later, so a failure is a trace line, not an error.
    if let Err(err) = write(&path, &known) {
        crate::output::verbose(&format!(
            "could not record this deployment in {}: {err:#}",
            path.display()
        ));
    }
}

/// Record that the deployment in `dir` uses the volumes of `name` too: a
/// directory that another one with the same name replaced in the record, or the
/// chap-admin directory of `init --adopt`. `cleanup` keeps the volumes while
/// any of them is there.
pub fn record_other(name: &str, dir: &Path) {
    if cfg!(test) {
        return;
    }
    let _lock = locked();
    if let Err(err) = add_other(name, dir) {
        crate::output::warn(&format!(
            "{} is not in the record of `chap-devops cleanup`, so do not run that command while you \
             need its data: {err:#}",
            dir.display()
        ));
    }
}

fn add_other(name: &str, dir: &Path) -> crate::error::Result<()> {
    let path = others_file();
    let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut others = load_others(&path)?;
    let dirs = others.entry(name.to_string()).or_default();
    if dirs.contains(&dir) {
        return Ok(());
    }
    dirs.push(dir);
    write(&path, &others)
}

/// The other directories of each name. A file that cannot be read is an error,
/// not an empty record: each entry protects data.
fn load_others(path: &Path) -> crate::error::Result<BTreeMap<String, Vec<PathBuf>>> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(anyhow::anyhow!("reading {}: {e}", path.display())),
    };
    yaml_serde::from_str(&text).map_err(|e| anyhow::anyhow!("reading {}: {e}", path.display()))
}

/// Hold the records still while they are read and written again, so two
/// commands do not lose an entry of each other. Best effort.
fn locked() -> Option<std::fs::File> {
    let dir = crate::paths::data_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let lock = std::fs::File::create(dir.join(".deployments.lock")).ok()?;
    lock.lock().ok()?;
    Some(lock)
}

/// The first of `others` that may still use the volumes of `name`: every one
/// that is not proven to be gone.
fn still_used_by<'a>(name: &str, others: &'a [PathBuf]) -> Option<&'a Path> {
    others
        .iter()
        .find(|dir| absence(name, dir).is_err() || moved_to(name, dir).is_some())
        .map(PathBuf::as_path)
}

/// Drop these projects from the record: what `chap-devops cleanup` took away.
pub fn forget(names: &[String]) -> crate::error::Result<()> {
    let _lock = locked();
    let path = others_file();
    let mut others = load_others(&path)?;
    let before = others.len();
    others.retain(|name, _| !names.contains(name));
    if others.len() != before {
        write(&path, &others)?;
    }
    let path = file();
    let mut known: BTreeMap<String, PathBuf> = load_from(&path);
    let before = known.len();
    known.retain(|name, _| !names.contains(name));
    if known.len() == before {
        return Ok(());
    }
    write(&path, &known)
}

/// Whether the deployment recorded as `name` in `dir` is still there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Presence {
    /// The directory holds it.
    Present,
    /// Provably gone, and the evidence: the directory was deleted from a
    /// parent that is still there, or from a tree whose nearest remaining
    /// directory cannot be an unmounted disk (see [`could_be_unmounted`]), or
    /// it now holds a deployment of another name (`chap-devops init --force`
    /// wrote over it). No directory near the old one holds it either.
    Gone(String),
    /// The directory and its parent are missing, and the nearest directory
    /// that remains could be where a disk mounts. Kept, like
    /// [`Presence::Unsure`]; told apart so that many of them make one line.
    Unmounted(String),
    /// Neither can be proven, and why. Kept, because deleting a live
    /// deployment's data is the one mistake that cannot be undone.
    Unsure(String),
}

/// Where the deployment recorded as `name` in `dir` stands. Only the name in
/// `project.yaml` is read, so a typo in another state file does not make a
/// deployment look gone.
pub fn presence(name: &str, dir: &Path) -> Presence {
    let evidence = match absence(name, dir) {
        Ok(evidence) => evidence,
        Err(other) => return other,
    };
    let others = match load_others(&others_file()) {
        Ok(others) => others,
        Err(err) => {
            return Presence::Unsure(format!("{err:#}; fix that file, then run this again"));
        }
    };
    if let Some(other) = still_used_by(name, others.get(name).map_or(&[], Vec::as_slice)) {
        return Presence::Unsure(format!(
            "{} used the same volumes and may still need them; remove them with `docker volume \
             rm` once you are sure",
            other.display()
        ));
    }
    match moved_to(name, dir) {
        Some(now) => Presence::Unsure(format!(
            "it is in {} now; `chap-devops -C {} sync` records that",
            now.display(),
            now.display()
        )),
        None => Presence::Gone(evidence),
    }
}

/// The evidence that `dir` does not hold the deployment `name` any more, or
/// the [`Presence`] that says it does, or that this cannot be known. An error
/// from the file system is never evidence: a parent directory without search
/// permission hides a deployment that is there.
fn absence(name: &str, dir: &Path) -> Result<String, Presence> {
    let there = dir.try_exists().map_err(|e| {
        Presence::Unsure(format!(
            "{} cannot be read ({e}); make it readable, then run this again",
            dir.display()
        ))
    })?;
    if there {
        return match Project::recorded_name(dir) {
            Ok(Some(recorded)) if recorded == name => Err(Presence::Present),
            Ok(Some(recorded)) => Ok(format!("the directory now holds the deployment {recorded}")),
            Ok(None) => Err(Presence::Unsure(format!(
                "{} records no compose project name; `chap-devops -C {} sync` writes it",
                dir.display(),
                dir.display()
            ))),
            Err(err) => Err(Presence::Unsure(format!(
                "{err:#}; fix that file, then run this again"
            ))),
        };
    }
    if let Some(link) = dir
        .ancestors()
        .find(|path| path.is_symlink() && !path.exists())
    {
        return Err(Presence::Unsure(format!(
            "{} is a symbolic link to a path that is missing, as on a disk that is not mounted; \
             mount it, or remove its volumes with `docker volume rm` once you are sure",
            link.display()
        )));
    }
    if can_be_a_mount_point(dir) {
        return Err(Presence::Unmounted(format!(
            "{} is missing, and a disk can mount there; mount it, or remove its volumes with \
             `docker volume rm` once you are sure",
            dir.display()
        )));
    }
    match dir.parent() {
        Some(parent) if parent.exists() && !is_empty(parent) => Ok(format!(
            "the directory is missing, and {} is still there",
            parent.display()
        )),
        Some(parent) if parent.exists() => Err(Presence::Unmounted(format!(
            "{} is missing and {} is empty, as on a disk that is not mounted; mount it, or remove \
             its volumes with `docker volume rm` once you are sure",
            dir.display(),
            parent.display()
        ))),
        _ if !could_be_unmounted(dir) => Ok(format!(
            "the directory is missing, and {} still holds other files",
            nearest_ancestor(dir).unwrap_or(dir).display()
        )),
        _ => Err(Presence::Unmounted(format!(
            "{} is missing along with its parent directory, as on a disk that is not mounted; \
             mount it, or remove its volumes with `docker volume rm` once you are sure",
            dir.display()
        ))),
    }
}

/// Where disks mount, on macOS and on Linux.
const MOUNT_ROOTS: [&str; 6] = [
    "/Volumes",
    "/mnt",
    "/media",
    "/run/media",
    "/net",
    "/Network",
];

fn under_a_mount_root(dir: &Path) -> bool {
    MOUNT_ROOTS.iter().any(|root| dir.starts_with(root))
}

/// Whether a disk can mount at `dir` itself: a deployment at the top of a disk.
/// Its parent holds the other disks, so the parent proves nothing. Linux
/// desktops mount at `/media/USER/DISK`, and any disk can mount at `/data`.
fn can_be_a_mount_point(dir: &Path) -> bool {
    let Some(parent) = dir.parent() else {
        return true;
    };
    let per_user = |path: &Path| path == Path::new("/media") || path == Path::new("/run/media");
    parent.parent().is_none()
        || MOUNT_ROOTS.iter().any(|root| parent == Path::new(root))
        || parent.parent().is_some_and(per_user)
}

/// The nearest directory above `dir` that is there.
fn nearest_ancestor(dir: &Path) -> Option<&Path> {
    dir.ancestors().skip(1).find(|a| a.exists())
}

/// Whether `dir` holds nothing, or does not say what it holds.
fn is_empty(dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Ok(mut entries) => entries.next().is_none(),
        Err(_) => true,
    }
}

/// Whether the missing `dir` could be on a disk that is not mounted.
///
/// It could when `dir` is under a place where disks mount (`/Volumes` on
/// macOS; `/mnt`, `/media` and `/run/media` on Linux; the network mounts),
/// and otherwise when the nearest directory above it that is still there is
/// a filesystem root (a disk can mount at `/data`) or empty (a mount point
/// with no disk on it). Any other directory that still holds files means the
/// tree was deleted, for example a whole temporary directory: a disk does not
/// mount inside a directory that has other files beside the mount point.
pub fn could_be_unmounted(dir: &Path) -> bool {
    if under_a_mount_root(dir) {
        return true;
    }
    match nearest_ancestor(dir) {
        Some(nearest) => nearest.parent().is_none() || is_empty(nearest),
        None => true,
    }
}

/// The directory that holds the deployment `name` now, when it was moved from
/// `dir` to a place chap-devops can find: beside the old one, or in the same
/// place in a tree that was renamed. A deployment moved anywhere else is not
/// found, so `chap-devops cleanup` prints its evidence before it asks.
fn moved_to(name: &str, dir: &Path) -> Option<PathBuf> {
    // Docker is not asked where the deployment runs: `cleanup` keeps every
    // deployment that has a container.
    let mut found = claimed_elsewhere(name, dir, &|| None);
    if found.is_empty() {
        found = same_name(name, dir, renamed_trees(dir));
    }
    found.into_iter().next()
}

/// Where `dir` would be if one of the missing directories above it was
/// renamed: `/srv/new/demo` for a missing `/srv/old/demo`.
fn renamed_trees(dir: &Path) -> Vec<PathBuf> {
    let Some(nearest) = nearest_ancestor(dir) else {
        return Vec::new();
    };
    let Ok(missing) = dir.strip_prefix(nearest) else {
        return Vec::new();
    };
    let below: PathBuf = missing.components().skip(1).collect();
    let Ok(entries) = std::fs::read_dir(nearest) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path().join(&below))
        .collect()
}

/// The other directories that record the compose project name `name`: the
/// recorded deployments, the directories beside `dir` and, when
/// `compose_ls` answers, the deployments docker knows. Two such directories
/// share every container and volume, so `chap-devops down --volumes` in one of
/// them deletes the data of both.
pub fn claimed_elsewhere(
    name: &str,
    dir: &Path,
    compose_ls: &dyn Fn() -> Option<String>,
) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = load().into_values().collect();
    candidates.extend(crate::ports::sibling_dirs(dir));
    if let Some(text) = compose_ls() {
        candidates.extend(crate::docker::compose_ls_dirs(&text));
    }
    same_name(name, dir, candidates)
}

/// The `candidates` other than `dir` whose `project.yaml` records `name`,
/// each one once, in the resolved spelling.
pub fn same_name(name: &str, dir: &Path, candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    let own = crate::ports::real_path(dir);
    let mut found: Vec<PathBuf> = Vec::new();
    for path in candidates {
        let real = crate::ports::real_path(&path);
        if real == own || found.contains(&real) {
            continue;
        }
        if matches!(Project::recorded_name(&real), Ok(Some(recorded)) if recorded == name) {
            found.push(real);
        }
    }
    found
}

/// The warning for a directory that records the same compose project name
/// as this deployment, with the way out.
pub fn shared_name_line(name: &str, other: &Path) -> String {
    format!(
        "{} also records the compose project name {name}, so the two directories use the \
         same containers and volumes; use only one of them, or remove {}",
        other.display(),
        other.display()
    )
}

/// Write the record through a temporary file of this process's own, so two
/// chap-devops saving at once cannot rename each other's half-written file.
fn write<T: serde::Serialize>(path: &Path, known: &T) -> crate::error::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| anyhow::anyhow!("creating {}: {e}", parent.display()))?;
    }
    let body = yaml_serde::to_string(known)?;
    let tmp = path.with_file_name(format!(".deployments.{}.tmp", std::process::id()));
    std::fs::write(&tmp, body).map_err(|e| anyhow::anyhow!("writing {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path)
        .map_err(|e| anyhow::anyhow!("renaming {} to {}: {e}", tmp.display(), path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests;
