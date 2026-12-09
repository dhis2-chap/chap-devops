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
    /// The key starts a block of lines the operator wrote, so it was left
    /// alone: one line cannot replace a block without losing what is in it.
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
/// A key whose value is on the lines below it, such as an `authentication:`
/// block with tokens in it, is the operator's: it is left as it is, and the
/// result is [`KeyEdit::Kept`].
pub fn set_config_key(body: &str, key: &str, value: &str) -> (String, KeyEdit) {
    let wanted = format!("{key}: {value}");
    let mut out = String::with_capacity(body.len() + wanted.len() + 2);
    let mut edit = KeyEdit::Appended;
    for line in body.lines() {
        match top_level_value(line, key) {
            Some(rest) if edit == KeyEdit::Appended && is_block(rest) => {
                return (body.to_string(), KeyEdit::Kept);
            }
            Some(rest) if edit == KeyEdit::Appended => {
                // The operator's comment on this line says why the value is
                // what it is, so it comes across with its own spacing.
                let replacement = format!("{wanted}{}", trailing_comment(rest));
                edit = if replacement == line {
                    KeyEdit::Unchanged
                } else {
                    KeyEdit::Rewritten
                };
                out.push_str(&replacement);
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

/// Whether the text after `key:` leaves the value to the lines below it.
fn is_block(rest: &str) -> bool {
    rest[..rest.len() - trailing_comment(rest).len()]
        .trim()
        .is_empty()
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
    let (out, edit) = set_config_key(&body, OGS_AUTH_KEY, read_only_value(read_only));
    if matches!(edit, KeyEdit::Unchanged | KeyEdit::Kept) {
        return Ok(Some(edit));
    }
    std::fs::write(&path, out).map_err(|e| anyhow::anyhow!("writing {}: {e}", path.display()))?;
    Ok(Some(edit))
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
                .any(|line| top_level_value(line, OGS_STORAGE_KEY).map(str::trim) == Some(&s3)) =>
        {
            LOCAL_STORAGE_VALUE
        }
        false => return Ok(None),
    };
    let (out, edit) = set_config_key(&body, OGS_STORAGE_KEY, wanted);
    if matches!(edit, KeyEdit::Unchanged | KeyEdit::Kept) {
        return Ok(None);
    }
    if check {
        return Ok(Some(path));
    }
    std::fs::write(&path, out).map_err(|e| anyhow::anyhow!("writing {}: {e}", path.display()))?;
    Ok(Some(path))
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
    let (out, _) = set_config_key(&body, OGS_PLUGINS_KEY, OGS_PLUGINS_TARGET);
    std::fs::write(&path, out).map_err(|e| anyhow::anyhow!("writing {}: {e}", path.display()))?;
    Ok(Some(path))
}
