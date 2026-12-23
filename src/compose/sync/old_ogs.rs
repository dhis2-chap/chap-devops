//! An OGS release from before its authentication and its S3 storage.

use crate::components::{OGS_CONFIG_FILE, OGS_DIR, OGS_TAG_ENV_VAR};
use crate::project::{ENV_FILE, Project};

/// The OGS tag that `.env` pins, when it is a release up to 0.2, which reads
/// neither `authentication` nor `storage` in its instance config.
pub fn old_ogs_tag(project: &Project) -> Option<String> {
    if !project.state.components.ogs.enabled {
        return None;
    }
    let env = std::fs::read_to_string(project.dir.join(ENV_FILE)).unwrap_or_default();
    crate::auth::active_value(&env, OGS_TAG_ENV_VAR).filter(|tag| is_old(tag))
}

/// A digest after the tag does not change which release it is.
pub(super) fn is_old(tag: &str) -> bool {
    let version = tag.split('@').next().unwrap_or_default();
    let mut parts = version.split('.');
    parts.next() == Some("0") && matches!(parts.next(), Some("0" | "1" | "2"))
}

/// What an old OGS ignores of the settings of this deployment, and the way out.
/// OGS says nothing about a key that it does not know.
pub fn old_ogs_warning(project: &Project) -> Option<String> {
    let tag = old_ogs_tag(project)?;
    let read_only = super::is_read_only(&project.dir);
    let what = match (read_only, project.state.components.s3.enabled) {
        (true, true) => "accepts changes from everyone and does not use the S3 store",
        (true, false) => "accepts changes from everyone, although it is set to read-only",
        (false, true) => "does not use the S3 store",
        (false, false) => return None,
    };
    let keys = match (read_only, project.state.components.s3.enabled) {
        (true, true) => "`authentication` and `storage`",
        (true, false) => "`authentication`",
        _ => "`storage`",
    };
    Some(format!(
        "OGS {tag} {what}: it does not read {keys} in `{OGS_DIR}/{OGS_CONFIG_FILE}`; remove \
         `{OGS_TAG_ENV_VAR}` from `.env`, then run `chap-devops up`"
    ))
}
