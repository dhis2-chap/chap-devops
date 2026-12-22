//! The pulls before a `chap-devops chap` or `chap-devops chapkit` run.
//!
//! chap-devops pulls the image itself, before `docker run`. Then the progress
//! is the one `chap-devops up` draws, and a pull that fails is said as such
//! rather than as a run that failed.

use super::plan;
use crate::cli::ChapImage;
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

/// Refuse a run under `--offline` that needs an image this docker does not
/// have: docker would pull it.
pub(crate) fn refuse_offline(ctx: &Ctx, reference: &str) -> Result<()> {
    if !ctx.registry.offline || docker::image_is_local(reference) {
        return Ok(());
    }
    Err(anyhow::anyhow!(
        "--offline pulls nothing, and this docker does not have {reference}; run this once \
         without --offline"
    ))
}

/// The end of the line before a run that pulls its image: its size.
pub(crate) fn size_note(reference: &str, image: ChapImage) -> String {
    match docker::image_is_local(reference) {
        true => String::new(),
        false => format!(
            "; the first run pulls it, about {} on disk",
            plan::approximate_size(image)
        ),
    }
}

/// Pull `reference` when this docker does not have it. Under `--offline`,
/// [`refuse_offline`] comes first.
pub(crate) fn pull_missing(reference: &str) -> Result<()> {
    if docker::image_is_local(reference) || docker::pull_image(reference) {
        return Ok(());
    }
    Err(anyhow::anyhow!(
        "could not pull {reference}; the message from docker is above, and `chap-devops doctor` \
         checks the connection to the registry"
    ))
}
