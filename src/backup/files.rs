//! Which project files a backup holds, copying them, and the scratch
//! directory an archive is staged in.

use super::Manifest;
use super::TMP_DIR;
use crate::error::Result;
use std::path::{Path, PathBuf};

/// The project files a backup holds, relative to the project directory and in
/// a stable order: `.env`, then `.chap-devops/**`, then the directory of every
/// component that owns one in [`crate::components::Component::ALL`] order
/// (`ogs/**`, then `dhis2/**`), then the root `compose*.yml`.
///
/// `.chap-devops/tmp/` is scratch space (this is where the archive is staged) and
/// half-written `.tmp` state files are transient, so neither is included.
/// Compose files are taken from the project root only; a `compose.yml` in a
/// subdirectory belongs to something else.
///
/// The component directories are in here because what they hold is the
/// operator's own, not a rendered artifact: `chap-devops sync` only ever creates a
/// missing `ogs/geoservice.yaml` or `dhis2/dhis.conf`, so nothing can
/// rebuild the edits made to one, and DHIS2 does not start at all without its.
/// [`crate::components::Component::dir`] is asked rather than any of them being
/// named here, because a name in this function is a name the next component is
/// forgotten from - which is exactly how `dhis2/dhis.conf` came to be missing
/// from every archive.
///
/// A directory is taken whether or not its component is enabled right now: a
/// file that exists is one somebody wrote, `chap-devops components disable` says the
/// directory is left alone because it is the operator's, and a backup that
/// dropped it the moment the component went off would lose it at the one moment
/// nothing else is looking after it.
///
/// A directory that does not exist holds nothing. A directory or an entry that
/// cannot be read is an error: an archive without the files in it would look
/// complete and restore without them.
pub fn project_files(dir: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if dir.join(crate::project::ENV_FILE).is_file() {
        out.push(crate::project::ENV_FILE.to_string());
    }

    let chap_devops = dir.join(crate::project::CHAP_DEVOPS_DIR);
    let mut state = Vec::new();
    collect_under(&chap_devops, crate::project::CHAP_DEVOPS_DIR, &mut state)?;
    state.sort();
    out.extend(state);

    for owned in crate::components::Component::ALL
        .iter()
        .filter_map(|component| component.dir())
    {
        let mut files = Vec::new();
        collect_under(&dir.join(owned), owned, &mut files)?;
        files.sort();
        out.extend(files);
    }

    let mut compose = Vec::new();
    for entry in read_dir(dir)? {
        let entry = entry.map_err(|e| unreadable(dir, &e))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_compose_file(&name) && entry.path().is_file() {
            compose.push(name);
        }
    }
    compose.sort();
    out.extend(compose);
    Ok(out)
}

/// `read_dir`, with the error that says which directory and what to do.
fn read_dir(dir: &Path) -> Result<std::fs::ReadDir> {
    std::fs::read_dir(dir).map_err(|e| unreadable(dir, &e))
}

/// The error for a directory the backup cannot read.
fn unreadable(dir: &Path, err: &std::io::Error) -> anyhow::Error {
    anyhow::anyhow!(
        "could not read {}: {err}; the archive would miss its files, so make it readable and \
         run `chap-devops backup create` again",
        dir.display()
    )
}

/// Whether `rel` is a file that belongs to a running command and not to the
/// deployment: the state lock, a `chap-devops run` lock, the scratch directory
/// `.chap-devops/tmp/`, or a half-written `.NAME.tmp`. A backup leaves these out,
/// and a restore refuses an archive that has them.
pub fn is_transient(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if name.starts_with('.') && name.ends_with(".tmp") {
        return true;
    }
    let Some(state) = rel
        .strip_prefix(crate::project::CHAP_DEVOPS_DIR)
        .and_then(|rest| rest.strip_prefix('/'))
    else {
        return false;
    };
    state == crate::project::LOCK_FILE
        || state.starts_with(&format!("{TMP_DIR}/"))
        || (!state.contains('/') && state.ends_with(".lock"))
}

/// Whether a project-root file name is one of the compose files: `compose*.yml`.
pub fn is_compose_file(name: &str) -> bool {
    name.starts_with("compose") && name.ends_with(".yml")
}

/// Every file under `dir`, as `prefix/...` paths with forward slashes.
///
/// A `dir` that does not exist holds nothing; one that cannot be read is an
/// error. The files of running commands are left out: see [`is_transient`].
fn collect_under(dir: &Path, prefix: &str, out: &mut Vec<String>) -> Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(unreadable(dir, &e)),
    };
    for entry in entries {
        let entry = entry.map_err(|e| unreadable(dir, &e))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{prefix}/{name}");
        if entry.path().is_dir() {
            // The staging directory of the backup being taken right now.
            if prefix == crate::project::CHAP_DEVOPS_DIR && name == TMP_DIR {
                continue;
            }
            collect_under(&entry.path(), &path, out)?;
        } else if !is_transient(&path) {
            out.push(path);
        }
    }
    Ok(())
}

/// Whether an archive-style `a/b/c` path stays inside the directory it is
/// joined to: no empty, `.` or `..` part, no leading `/`, and on Windows no
/// backslash or drive. Elsewhere these two are characters like any other, as
/// in `2024-01-01T00:00.csv`. A manifest is read from the archive, so its
/// paths are only as trustworthy as the file, and [`join_relative`] would
/// follow a `..` out.
pub fn is_contained_relative(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.contains('\0')
        && !(cfg!(windows) && rel.contains(['\\', ':']))
        && rel
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Refuse an archive whose manifest names a path or a name that chap-devops
/// never writes, before a restore touches anything.
///
/// A member path goes to `tar` and becomes a path in the stage, and a model's
/// data directory goes into the `sh -c` of its init container. So a member
/// must have exactly the name that `chap-devops backup create` gives it, a
/// deployment file must be a plain relative path, and a model must have a
/// plain service id and a plain absolute directory.
pub fn check_manifest_files(manifest: &Manifest, archive: &Path) -> Result<()> {
    let refuse = |what: &str, value: &str| {
        Err(anyhow::anyhow!(
            "{} lists {what} `{value}`, which chap-devops never writes; this archive was \
             changed after `chap-devops backup create` made it - restore from another one",
            archive.display()
        ))
    };
    // A lock in the archive would be renamed over the lock this restore
    // holds, and a second command could then take the new one.
    if let Some(rel) = manifest
        .files
        .iter()
        .find(|rel| !is_contained_relative(rel) || is_transient(rel))
    {
        return refuse("the deployment file", rel);
    }
    if let Some(db) = &manifest.database
        && db.path != super::DB_MEMBER
    {
        return refuse("the member", &db.path);
    }
    for part in &manifest.components {
        if let Some(path) = &part.path
            && !is_member_of_volume(path, &part.volume)
        {
            return refuse("the member", path);
        }
    }
    for model in &manifest.models {
        let plain = !model.service_id.is_empty()
            && model
                .service_id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !plain {
            return refuse("the service id", &model.service_id);
        }
        if let Some(path) = &model.path
            && *path != super::model_member(&model.service_id)
        {
            return refuse("the member", path);
        }
        if crate::compose::apply::check_data_dir(&model.data_dir).is_err() {
            return refuse("the data directory", &model.data_dir);
        }
    }
    Ok(())
}

/// Whether `path` is the name a backup gives the data of the component volume
/// `volume`: its tar, or the dump of the DHIS2 database.
fn is_member_of_volume(path: &str, volume: &str) -> bool {
    let known = super::COMPONENT_VOLUMES
        .iter()
        .find(|part| part.volume == volume);
    known.is_some_and(|part| {
        path == super::component_member(part.member)
            || (volume == crate::compose::render::DHIS2_DB_VOLUME && super::is_dhis2_db_dump(path))
    })
}

/// Refuse a file that the unpacked archive does not have, that is not a plain
/// file, or that is reached through a symbolic link. `tar` unpacks a link as a link, and a copy
/// through it would put a file from elsewhere on this machine into the
/// deployment. `chap-devops backup create` copies files, never links.
pub fn check_unpacked_file(from: &Path, rel: &str, archive: &Path) -> Result<()> {
    let refuse = || {
        Err(anyhow::anyhow!(
            "{} has `{rel}` as a link or as something other than a file, which chap-devops \
             never writes; this archive was changed after `chap-devops backup create` made it - \
             restore from another one",
            archive.display()
        ))
    };
    if !is_contained_relative(rel) {
        return refuse();
    }
    let mut path = from.to_path_buf();
    let parts: Vec<&str> = rel.split('/').collect();
    for (i, part) in parts.iter().enumerate() {
        path.push(part);
        let meta = std::fs::symlink_metadata(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => anyhow::anyhow!(
                "{} does not hold `{rel}`, which its manifest lists, so the archive is not \
                 complete; restore from another one",
                archive.display()
            ),
            _ => anyhow::anyhow!("reading {}: {e}", path.display()),
        })?;
        let last = i + 1 == parts.len();
        let plain = match last {
            true => meta.file_type().is_file(),
            false => meta.file_type().is_dir(),
        };
        if !plain {
            return refuse();
        }
    }
    Ok(())
}

/// Copy `rel` from `from` to `to`, creating the parent directories.
pub fn copy_file(from: &Path, to: &Path, rel: &str) -> Result<()> {
    if !is_contained_relative(rel) {
        return Err(anyhow::anyhow!(
            "refusing to copy `{rel}`: it is not a path inside {}",
            to.display()
        ));
    }
    let src = join_relative(from, rel);
    let dst = join_relative(to, rel);
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| anyhow::anyhow!("creating {}: {e}", parent.display()))?;
    }
    // Through a temporary file and a rename, so a restore that stops part-way
    // leaves each file either as it was or as the archive has it, never half.
    let name = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dst.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::copy(&src, &tmp)
        .map_err(|e| anyhow::anyhow!("copying {} to {}: {e}", src.display(), tmp.display()))?;
    std::fs::rename(&tmp, &dst).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        anyhow::anyhow!("renaming {} to {}: {e}", tmp.display(), dst.display())
    })?;
    Ok(())
}

/// Resolve an archive-style `a/b/c` path against a directory.
pub fn join_relative(root: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(root.to_path_buf(), |acc, part| acc.join(part))
}

/// A scratch directory under `.chap-devops/tmp/`, removed when it goes out of scope.
///
/// It lives inside the project so the staged copy and the finished archive are
/// on the same filesystem, which keeps a multi-gigabyte model volume off
/// `/tmp` (often a small tmpfs) and makes the final rename cheap.
///
/// Each stage holds a lock on `<dir>.lock` beside it for as long as it lives.
/// A run that was killed cannot remove its stage, so the next stage, of a
/// backup or of a restore, removes every stage whose lock nobody holds.
#[derive(Debug)]
pub struct Stage {
    pub dir: PathBuf,
    lock: Option<std::fs::File>,
}

impl Stage {
    /// Create `.chap-devops/tmp/<prefix>-<pid>` under `chap_devops_dir`, and remove the
    /// stages of earlier runs that stopped before they could.
    pub fn new(chap_devops_dir: &Path, prefix: &str) -> Result<Stage> {
        let tmp = chap_devops_dir.join(TMP_DIR);
        let dir = tmp.join(format!("{prefix}-{}", std::process::id()));
        std::fs::create_dir_all(&tmp)
            .map_err(|e| anyhow::anyhow!("creating {}: {e}", tmp.display()))?;
        // The lock before the directory: a directory without a lock file is
        // then always one that nobody is still writing.
        let lock_path = lock_path(&dir);
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(|e| anyhow::anyhow!("creating {}: {e}", lock_path.display()))?;
        lock.try_lock()
            .map_err(|e| anyhow::anyhow!("locking {}: {e}", lock_path.display()))?;
        remove_stale_stages(&tmp, &dir);
        // A crashed earlier run with the same pid may have left one behind.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)
            .map_err(|e| anyhow::anyhow!("creating {}: {e}", dir.display()))?;
        // The dumps and the copy of `.env` land here, so only the owner may
        // look inside.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| anyhow::anyhow!("protecting {}: {e}", dir.display()))?;
        }
        Ok(Stage {
            dir,
            lock: Some(lock),
        })
    }

    /// `self.dir/rel`, with the parent directories created. A `rel` that
    /// would leave the stage is refused.
    pub fn path(&self, rel: &str) -> Result<PathBuf> {
        if !is_contained_relative(rel) {
            return Err(anyhow::anyhow!(
                "refusing `{rel}`: it is not a path inside {}",
                self.dir.display()
            ));
        }
        let path = join_relative(&self.dir, rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| anyhow::anyhow!("creating {}: {e}", parent.display()))?;
        }
        Ok(path)
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        // The handle closes before the file goes: Windows removes no open file.
        drop(self.lock.take());
        let _ = std::fs::remove_file(lock_path(&self.dir));
        // And `.chap-devops/tmp` itself, when this was the last stage in it: an
        // empty directory left behind would show up in the next backup.
        if let Some(parent) = self.dir.parent() {
            let _ = std::fs::remove_dir(parent);
        }
    }
}

/// `<dir>.lock`, beside the stage directory.
fn lock_path(dir: &Path) -> PathBuf {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    dir.with_file_name(format!("{name}.lock"))
}

/// Remove the stages in `tmp` that no running chap-devops holds: the ones a run
/// left behind when it was killed. Best-effort, and never `keep`, the stage
/// being made.
fn remove_stale_stages(tmp: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(tmp) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == keep || !path.is_dir() {
            continue;
        }
        let lock = lock_path(&path);
        let free = match std::fs::OpenOptions::new().write(true).open(&lock) {
            // Locked by nobody: its run has ended. The handle closes at the
            // end of this arm, before the file is removed.
            Ok(file) => file.try_lock().is_ok(),
            // No lock file: an older chap-devops made it, or its run removed the
            // lock and stopped before the directory was gone.
            Err(_) => true,
        };
        if free {
            let _ = std::fs::remove_dir_all(&path);
            let _ = std::fs::remove_file(&lock);
        }
    }
}
