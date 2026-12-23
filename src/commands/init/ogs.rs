//! `ogs/geoservice.yaml` at `init`: the scaffold with the `--ogs-*` values,
//! `--ogs-read-only`, and the record of what the file says.

use crate::cli::InitArgs;
use crate::commands::components::{ogs_values_unused, request, set_read_only};
use crate::compose::sync::{KeyEdit, is_read_only, write_ogs_config};
use crate::error::Result;
use crate::project::Project;
use std::path::PathBuf;

/// Write the OGS instance config, or keep the one that is there, and record
/// its read mode.
///
/// Before the sync inside `apply()`, so the `--ogs-*` values land in the file
/// rather than the example ones sync falls back to. Like `.env`, an existing
/// file is the operator's: what this run asked for and the file does not get
/// is a warning. The record follows the file, because OGS reads only that.
pub(super) fn settle_ogs_config(
    project: &mut Project,
    args: &InitArgs,
    written: &mut Vec<PathBuf>,
    warnings: &mut Vec<String>,
) -> Result<()> {
    if !project.state.components.ogs.enabled {
        return Ok(());
    }
    let wanted = request(&args.ogs);
    let asked_for = !wanted.is_empty();
    match write_ogs_config(&project.dir, &wanted.into_spec())? {
        Some(path) => written.push(path),
        None if asked_for => warnings.push(ogs_values_unused()),
        None => {}
    }
    if args.ogs_read_only {
        match set_read_only(project, true)? {
            (KeyEdit::Rewritten | KeyEdit::Appended, _) => written.push(project.ogs_config_path()),
            (KeyEdit::Kept, text) if !is_read_only(&project.dir) => warnings.push(text),
            (KeyEdit::Kept | KeyEdit::Unchanged, _) => {}
        }
    }
    project.state.components.ogs.read_only = is_read_only(&project.dir);
    Ok(())
}
