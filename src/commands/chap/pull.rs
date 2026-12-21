//! The pulls before a `chap-devops chap` or `chap-devops chapkit` run.
//!
//! chap-devops pulls the image itself, before `docker run`. Then the progress
//! is the one `chap-devops up` draws, and a pull that fails is said as such
//! rather than as a run that failed.

use super::plan;
use crate::commands::Ctx;
use crate::docker;
use crate::error::Result;
use crate::output;

/// Pull `reference` before the run when [`plan::pulls_first`] says so.
///
/// A failed pull is a warning, not an error: the image this machine has may
/// still run, and if there is none, [`pull_missing`] tries again.
pub(crate) fn pull_moving_tag(ctx: &Ctx, asked: Option<&str>, reference: &str) {
    if !plan::pulls_first(asked, ctx.registry.offline) {
        return;
    }
    output::notice(&format!(
        "pulling {reference}: the tag moves, and the image on this machine can be old"
    ));
    if !docker::pull_image(reference) {
        output::warn(&format!(
            "could not pull {reference}; the run uses the image on this machine, which can be \
             old; run `docker pull --platform {} {reference}` to see why",
            crate::compose::AMD64_PLATFORM
        ));
    }
}

/// Pull `reference` when this docker does not have it.
///
/// With `--offline` nothing is pulled here, and `docker run` does what it
/// does with an image it does not have.
pub(crate) fn pull_missing(ctx: &Ctx, reference: &str) -> Result<()> {
    if ctx.registry.offline || docker::image_is_local(reference) {
        return Ok(());
    }
    if docker::pull_image(reference) {
        return Ok(());
    }
    Err(anyhow::anyhow!(
        "could not pull {reference}; the message from docker is above, and `chap-devops doctor` \
         checks the connection to the registry"
    ))
}
