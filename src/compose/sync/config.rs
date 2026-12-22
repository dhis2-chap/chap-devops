//! The instance configs sync scaffolds, `ogs/geoservice.yaml` and
//! `dhis2/dhis.conf`, and the single keys it edits in the OGS one:
//! `authentication`, `storage` and `plugins_dir`.

use crate::components::{
    DHIS2_CONFIG_FILE, DHIS2_DIR, OGS_AUTH_KEY, OGS_CONFIG_FILE, OGS_DIR, OGS_PLUGINS_KEY,
    OGS_PLUGINS_TARGET, OGS_STORAGE_KEY, S3_ACCESS_KEY_ENV_VAR, S3_BUCKET, S3_CONTAINER_PORT,
    S3_REGION, S3_SECRET_KEY_ENV_VAR,
};
use crate::compose::render::{render_dhis2_config, render_ogs_config};
use crate::compose::spec::{Dhis2ConfigSpec, OgsConfigSpec};
use crate::error::Result;
use crate::project::Project;
use std::path::{Path, PathBuf};

/// Scaffold `ogs/geoservice.yaml` when the `ogs` component is on and the
/// file is not there yet.
///
/// Never overwrites: `chap-devops components enable ogs --ogs-country ...` writes it
/// with the values it was given, and this only covers the case where the
/// component is on and the file has gone missing - a fresh checkout of a
/// deployment whose `ogs/` was never committed, most of all.
pub(super) fn ensure_ogs_config(project: &Project, check: bool) -> Result<Option<PathBuf>> {
    if !project.state.components.ogs.enabled {
        return Ok(None);
    }
    let path = project.ogs_config_path();
    if path.is_file() {
        return Ok(None);
    }
    if check {
        return Ok(Some(path));
    }
    write_ogs_config(&project.dir, &OgsConfigSpec::default())?;
    Ok(Some(path))
}

/// Write `ogs/geoservice.yaml`, creating `ogs/` around it.
///
/// Returns the path when the file was written and `None` when one was already
/// there: the scaffold is a starting point, not something to put back.
pub fn write_ogs_config(dir: &Path, spec: &OgsConfigSpec) -> Result<Option<PathBuf>> {
    let ogs = dir.join(OGS_DIR);
    let path = ogs.join(OGS_CONFIG_FILE);
    if path.is_file() {
        return Ok(None);
    }
    std::fs::create_dir_all(&ogs)
        .map_err(|e| anyhow::anyhow!("creating {}: {e}", ogs.display()))?;
    std::fs::write(&path, render_ogs_config(spec))
        .map_err(|e| anyhow::anyhow!("writing {}: {e}", path.display()))?;
    Ok(Some(path))
}

/// Scaffold `dhis2/dhis.conf` when the `dhis2` component is on and the file is
/// not there yet.
///
/// Never overwrites: `chap-devops components enable dhis2` writes it the first time,
/// and this covers the case where the component is on and the file has gone -
/// a fresh checkout of a deployment whose `dhis2/` was never committed, most of
/// all. Without the file DHIS2 does not start at all, so a missing one is worth
/// putting back.
pub(super) fn ensure_dhis2_config(project: &Project, check: bool) -> Result<Option<PathBuf>> {
    if !project.state.components.dhis2.enabled {
        return Ok(None);
    }
    let path = dhis2_config_path(&project.dir);
    if path.is_file() {
        return Ok(None);
    }
    if check {
        return Ok(Some(path));
    }
    write_dhis2_config(&project.dir, &Dhis2ConfigSpec::default())?;
    Ok(Some(path))
}

/// Where a deployment keeps its DHIS2 instance config.
pub fn dhis2_config_path(dir: &Path) -> PathBuf {
    dir.join(DHIS2_DIR).join(DHIS2_CONFIG_FILE)
}

/// Write `dhis2/dhis.conf`, creating `dhis2/` around it.
///
/// Returns the path when the file was written and `None` when one was already
/// there: the scaffold is a starting point, not something to put back.
pub fn write_dhis2_config(dir: &Path, spec: &Dhis2ConfigSpec) -> Result<Option<PathBuf>> {
    let dhis2 = dir.join(DHIS2_DIR);
    let path = dhis2.join(DHIS2_CONFIG_FILE);
    if path.is_file() {
        return Ok(None);
    }
    std::fs::create_dir_all(&dhis2)
        .map_err(|e| anyhow::anyhow!("creating {}: {e}", dhis2.display()))?;
    std::fs::write(&path, render_dhis2_config(spec))
        .map_err(|e| anyhow::anyhow!("writing {}: {e}", path.display()))?;
    Ok(Some(path))
}

/// What [`set_config_key`] found in `ogs/geoservice.yaml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEdit {
    /// The key was already set to this value; nothing changed.
    Unchanged,
    /// Its line was rewritten in place.
    Rewritten,
    /// The file did not have the key, so it was added at the end.
    Appended,
    /// The value is one the operator wrote, so it was left alone: to replace
    /// it would lose what is in it, such as a token.
    Kept,
}

/// Set one top-level key of an OGS instance config, and nothing else.
///
/// The file is the operator's: it carries their comments, their dataset list
/// and their scheduler, so this rewrites the one line that assigns `key` and
/// leaves every other byte alone, appending the key when the file does not have
/// it. Text rather than a serde round trip for exactly that reason - parsing
/// and re-emitting the document would drop every comment in it.
///
/// Only a top-level key counts, so a `read_only:` nested inside some other
/// block is not mistaken for this one, and neither is a commented line: the
/// commented `# read_only: true` that a note explains is still only a note.
/// A trailing comment on the line survives the rewrite.
///
/// Only a value that is equal to one of `ours`, the values chap-devops writes
/// for this key, is replaced. Every other one is the operator's, on the same
/// line or in a block below it: it is left as it is, and the result is
/// [`KeyEdit::Kept`]. An `authentication` with tokens in it is such a value.
pub fn set_config_key(body: &str, key: &str, value: &str, ours: &[&str]) -> (String, KeyEdit) {
    let wanted = format!("{key}: {value}");
    let mut out = String::with_capacity(body.len() + wanted.len() + 2);
    let mut edit = KeyEdit::Appended;
    for line in body.lines() {
        match top_level_value(line, key) {
            Some(rest) if edit == KeyEdit::Appended && same_value(rest, value) => {
                return (body.to_string(), KeyEdit::Unchanged);
            }
            Some(rest) if edit == KeyEdit::Appended => {
                if !ours.iter().any(|our| same_value(rest, our)) {
                    return (body.to_string(), KeyEdit::Kept);
                }
                edit = KeyEdit::Rewritten;
                // The operator's comment on this line says why the value is
                // what it is, so it comes across with its own spacing.
                out.push_str(&wanted);
                out.push_str(trailing_comment(rest));
            }
            _ => out.push_str(line),
        }
        out.push('\n');
    }
    if edit != KeyEdit::Appended {
        return (out, edit);
    }
    // A blank line first, so an appended key reads as its own setting rather
    // than as a continuation of whatever the file happened to end on.
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&wanted);
    out.push('\n');
    (out, KeyEdit::Appended)
}

/// Whether an OGS instance config assigns a top-level `key`.
pub fn has_config_key(body: &str, key: &str) -> bool {
    body.lines()
        .any(|line| top_level_value(line, key).is_some())
}

/// Whether the text after `key:` is the value `value`, however it is spaced.
///
/// A key that leaves its value to the lines below it has none on its line, and
/// text that does not parse is no value chap-devops wrote.
fn same_value(rest: &str, value: &str) -> bool {
    let parse = |text: &str| yaml_serde::from_str::<yaml_serde::Value>(text).ok();
    parse(rest).is_some_and(|found| !found.is_null() && Some(found) == parse(value))
}

/// The inline comment of a value, whitespace and all, or `""`.
///
/// YAML needs whitespace before an inline `#`, which is also what tells one
/// apart from a `#` inside the value; the whitespace comes along so the
/// rewritten line is aligned exactly as the operator aligned it.
fn trailing_comment(rest: &str) -> &str {
    let Some(at) = rest
        .char_indices()
        .find(|(at, ch)| *ch == '#' && rest[..*at].ends_with([' ', '\t']))
        .map(|(at, _)| at)
    else {
        return "";
    };
    &rest[rest[..at].trim_end_matches([' ', '\t']).len()..]
}

/// The text after `key:` when `line` is that key's top-level assignment.
///
/// Top-level means column zero: YAML nests by indentation, so an indented
/// `read_only:` belongs to some other block and is none of our business.
fn top_level_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    if line.starts_with([' ', '\t', '#']) {
        return None;
    }
    line.strip_prefix(key)?.strip_prefix(':')
}

/// The `authentication` value that makes OGS read-only, or writable.
///
/// With authentication on and no tokens, OGS serves every read and refuses
/// every change. `enabled: false` turns that off again.
pub fn read_only_value(read_only: bool) -> &'static str {
    match read_only {
        true => "{enabled: true}",
        false => "{enabled: false}",
    }
}

/// Make OGS read-only or writable through `authentication` in
/// `ogs/geoservice.yaml`.
///
/// Returns `None` when there is no file to edit, which is the case a caller
/// reports rather than fails on: the component may not be enabled yet. A file
/// without the key is already writable, so `false` adds nothing to it.
pub fn set_read_only(dir: &Path, read_only: bool) -> Result<Option<KeyEdit>> {
    let path = dir.join(OGS_DIR).join(OGS_CONFIG_FILE);
    let Ok(body) = std::fs::read_to_string(&path) else {
        return Ok(None);
    };
    if !read_only && !has_config_key(&body, OGS_AUTH_KEY) {
        return Ok(Some(KeyEdit::Unchanged));
    }
    let ours = [read_only_value(true), read_only_value(false)];
    let (out, edit) = set_config_key(&body, OGS_AUTH_KEY, read_only_value(read_only), &ours);
    if matches!(edit, KeyEdit::Unchanged | KeyEdit::Kept) {
        return Ok(Some(edit));
    }
    replace_file(&path, &out)?;
    Ok(Some(edit))
}

/// Whether the OGS instance config in `dir` makes OGS read-only:
/// `authentication` is on, and no token can change anything. A file that is
/// not there or does not parse makes nothing read-only.
pub fn is_read_only(dir: &Path) -> bool {
    let read = || {
        let body = std::fs::read_to_string(dir.join(OGS_DIR).join(OGS_CONFIG_FILE)).ok()?;
        let config: yaml_serde::Value = yaml_serde::from_str(&body).ok()?;
        let auth = config.get(OGS_AUTH_KEY)?;
        let tokens = auth.get("tokens").and_then(|tokens| tokens.as_sequence());
        Some(auth.get("enabled")?.as_bool()? && tokens.is_none_or(|tokens| tokens.is_empty()))
    };
    read().unwrap_or(false)
}

/// The `storage` value that puts `catalog/` in the bucket of the `s3`
/// component. OGS fills in the two `${...}` from its environment.
pub fn s3_storage_value() -> String {
    format!(
        "{{backend: s3, bucket: {S3_BUCKET}, endpoint: \"http://s3:{S3_CONTAINER_PORT}\", \
         region: {S3_REGION}, access_key_id: \"${{{S3_ACCESS_KEY_ENV_VAR}}}\", \
         secret_access_key: \"${{{S3_SECRET_KEY_ENV_VAR}}}\"}}"
    )
}

/// The `storage` value that keeps `catalog/` in the data folder.
pub const LOCAL_STORAGE_VALUE: &str = "{backend: local}";

/// Keep `storage` in the OGS instance config in step with the `s3` component.
///
/// With the store on, `catalog/` goes in its bucket. With it off, a file that
/// names the store's bucket goes back to the data folder, and a file without
/// the key is left without it. A `storage` value of the operator's own, other
/// than ours, is theirs and stays. Returns the path when the file was (or with
/// `check`, would be) changed.
pub(super) fn ensure_storage_key(project: &Project, check: bool) -> Result<Option<PathBuf>> {
    let components = &project.state.components;
    if !components.ogs.enabled {
        return Ok(None);
    }
    let path = project.ogs_config_path();
    let Ok(body) = std::fs::read_to_string(&path) else {
        return Ok(None);
    };
    let s3 = s3_storage_value();
    let wanted = match components.s3.enabled {
        true => s3.as_str(),
        false
            if body
                .lines()
                .filter_map(|line| top_level_value(line, OGS_STORAGE_KEY))
                .any(|rest| same_value(rest, &s3)) =>
        {
            LOCAL_STORAGE_VALUE
        }
        false => return Ok(None),
    };
    let ours = [s3.as_str(), LOCAL_STORAGE_VALUE];
    let (out, edit) = set_config_key(&body, OGS_STORAGE_KEY, wanted, &ours);
    if matches!(edit, KeyEdit::Unchanged | KeyEdit::Kept) {
        return Ok(None);
    }
    if check {
        return Ok(Some(path));
    }
    replace_file(&path, &out)?;
    Ok(Some(path))
}

/// The warning for an OGS that keeps the operator's `storage` value while the
/// `s3` component is on, `None` when it uses the store.
///
/// [`ensure_storage_key`] does not touch the value, so the caller must not say
/// that OGS now uses the store. A value that names the store does use it.
pub fn own_storage_warning(project: &Project) -> Option<String> {
    let components = &project.state.components;
    if !components.ogs.enabled || !components.s3.enabled {
        return None;
    }
    let body = std::fs::read_to_string(project.ogs_config_path()).ok()?;
    let wanted = s3_storage_value();
    let ours = [wanted.as_str(), LOCAL_STORAGE_VALUE];
    if set_config_key(&body, OGS_STORAGE_KEY, &wanted, &ours).1 != KeyEdit::Kept {
        return None;
    }
    let endpoint = |body: &str| {
        let config: yaml_serde::Value = yaml_serde::from_str(body).ok()?;
        config.get(OGS_STORAGE_KEY)?.get("endpoint").cloned()
    };
    let line = format!("{OGS_STORAGE_KEY}: {wanted}");
    (endpoint(&body) != endpoint(&line)).then(|| {
        format!(
            "`{OGS_DIR}/{OGS_CONFIG_FILE}` has a `{OGS_STORAGE_KEY}` value of your own, so OGS does \
             not use the S3 store; to use the store, replace the value with `{line}`"
        )
    })
}

/// Point the instance config at the mounted plugin directory when the project
/// has one and the file does not name it yet.
///
/// Only ever adds the key: an operator who pointed `plugins_dir` somewhere else
/// meant it, and the mount is at a fixed path either way. Returns the path when
/// the file was (or with `check`, would be) changed.
pub(super) fn ensure_plugins_key(project: &Project, check: bool) -> Result<Option<PathBuf>> {
    if !project.state.components.ogs.enabled || !project.ogs_plugins_path().is_dir() {
        return Ok(None);
    }
    let path = project.ogs_config_path();
    let Ok(body) = std::fs::read_to_string(&path) else {
        return Ok(None);
    };
    if has_config_key(&body, OGS_PLUGINS_KEY) {
        return Ok(None);
    }
    if check {
        return Ok(Some(path));
    }
    let (out, _) = set_config_key(&body, OGS_PLUGINS_KEY, OGS_PLUGINS_TARGET, &[]);
    replace_file(&path, &out)?;
    Ok(Some(path))
}
/// Replace a file of the operator through a temporary file beside it, so a full
/// disk or a stop part-way leaves the old one. The mode and the owner stay, and
/// a symbolic link stays a link.
fn replace_file(path: &Path, body: &str) -> Result<()> {
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let name = real.file_name().unwrap_or_default().to_string_lossy();
    let tmp = real.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let written = std::fs::write(&tmp, body)
        .and_then(|()| std::fs::metadata(&real))
        .and_then(|meta| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                std::os::unix::fs::chown(&tmp, Some(meta.uid()), Some(meta.gid()))?;
            }
            std::fs::set_permissions(&tmp, meta.permissions())
        })
        .and_then(|()| std::fs::rename(&tmp, &real));
    written.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        anyhow::anyhow!("writing {}: {e}", path.display())
    })
}
