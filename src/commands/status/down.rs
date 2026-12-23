//! The error line for a chap-core that does not answer, and the way out.

use crate::compose::API_SERVICE;
use crate::status::{ApiHealth, StatusReport};

/// The one error line for a chap-core that is not up, or `None` when it is up
/// or not a part of this deployment.
pub(super) fn api_error(report: &StatusReport) -> Option<String> {
    match &report.api {
        // Not "not responding": something did respond, and the sentence says
        // whose it was and how to swap.
        ApiHealth::Down { .. } | ApiHealth::NotRunning { .. } if report.api_elsewhere.is_some() => {
            report.api_elsewhere.clone()
        }
        ApiHealth::Down { error } | ApiHealth::NotRunning { error } => {
            Some(down_message(report, error))
        }
        ApiHealth::Rejected { error } => Some(format!(
            "chap-core at {} is up and did not accept the API token: {error}",
            report.api_url
        )),
        ApiHealth::Up { .. } | ApiHealth::Off => None,
    }
}

/// The error line for an API that is not answering, plus what its own
/// container said about why.
///
/// `chap-core is not responding` is the symptom; the lines under it are the
/// cause, which is otherwise a `chap-devops logs chap` away and forty lines long.
pub(super) fn down_message(report: &StatusReport, error: &str) -> String {
    let mut text = format!("chap-core at {} is not responding: {error}", report.api_url);
    if let Some(way_out) = way_out(report) {
        text.push_str(&format!("; {way_out}"));
    }
    for line in crate::diagnose::lines(&report.unhealthy) {
        text.push('\n');
        text.push_str(&line);
    }
    text
}

/// What to do about a chap-core that does not answer: a chap-core that is
/// still starting is waited for, anything else is read in its log. `None` when
/// the report already has the lines of that log.
pub(crate) fn way_out(report: &StatusReport) -> Option<String> {
    if report.chap_core_elsewhere {
        // No container of this deployment runs it, so no `chap-devops logs` can say
        // why; the way out is where it does run.
        return Some(
            "this deployment does not run it, so start it there, or set another URL with \
             `chap-devops components enable chap-core --url URL`"
                .to_string(),
        );
    }
    if report.api_starting {
        return Some(
            "its container started moments ago and is still starting, so run `chap-devops status` \
             again in a moment"
                .to_string(),
        );
    }
    if report.api_absent {
        return Some(format!(
            "this deployment has no `{API_SERVICE}` container yet, so start it with `chap-devops up`"
        ));
    }
    report
        .api_failure()
        .is_none()
        .then(|| format!("`chap-devops logs {API_SERVICE}` says why"))
}
