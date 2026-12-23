//! What a restore says: its closing lines, and the state it leaves when it
//! does not finish.

use super::RestoreReport;
use crate::backup;
use crate::output;

/// What was restored, in one line: `restored 12 files, the chap_core
/// database, the data of chapkit-ewars-model`.
pub(super) fn restored_line(report: &RestoreReport) -> String {
    let mut parts = Vec::new();
    match report.files.len() {
        0 => {}
        1 => parts.push("1 file".to_string()),
        n => parts.push(format!("{n} files")),
    }
    if report.database {
        let name = report
            .plan
            .manifest
            .database
            .as_ref()
            .map(|d| d.name.as_str())
            .unwrap_or("chap-core");
        match report.datasets {
            true => parts.push(format!("the {name} database and its datasets")),
            false => parts.push(format!("the {name} database")),
        }
    }
    let volumes: Vec<&str> = report
        .models
        .iter()
        .chain(&report.components)
        .map(String::as_str)
        .collect();
    if !volumes.is_empty() {
        parts.push(format!("the data of {}", volumes.join(", ")));
    }
    match parts.is_empty() {
        true => "restored nothing".to_string(),
        false => format!("restored {}", parts.join(", ")),
    }
}

/// What a restore that did not finish leaves behind: what is restored, what
/// may be half-written, and which services it stopped.
pub(super) fn unfinished_line(report: &RestoreReport) -> String {
    let mut parts = vec![restored_line(report)];
    parts.extend(report.half_done.clone());
    if let Some(kept) = &report.env_backup {
        parts.push(format!("the `.env` from before is in `{kept}`"));
    }
    match report.stopped.len() {
        0 => {}
        1 => parts.push(format!(
            "{} was stopped and does not run",
            report.stopped[0]
        )),
        _ => parts.push(format!(
            "{} were stopped and do not run",
            report.stopped.join(", ")
        )),
    }
    parts.join("; ")
}

/// What was restored in one line, the details under `-v`, and the next step.
pub(super) fn say(report: &RestoreReport, lines: &mut output::Report) {
    lines.info(restored_line(report));
    for warning in &report.warnings {
        lines.warning(warning.as_str());
    }

    if !report.stopped.is_empty() {
        lines.hint(format!("stopped {} first", report.stopped.join(", ")));
    }
    if !report.files.is_empty() {
        lines.hint(format!("files: {}", report.files.join(", ")));
    }
    if !report.removed_state.is_empty() {
        lines.hint(format!(
            "removed {}: the archive has none, so this deployment has none now",
            report.removed_state.join(", ")
        ));
    }
    if let Some(kept) = &report.env_backup {
        lines.hint(format!("the previous .env is in {kept}"));
    }
    if !report.kept_credentials.is_empty() {
        lines.hint(format!(
            "kept this deployment's {} in .env: its database volumes stayed, and they open \
             only with these values",
            report.kept_credentials.join(", ")
        ));
    }
    if !report.database_warnings.is_empty() {
        lines.hint(format!(
            "pg_restore gave {} warning(s), shown above",
            report.database_warnings.len()
        ));
    }
    // The plan printed this before the confirmation. A takeover is repeated
    // as info, because it is the one thing to be sure of afterwards.
    let identity = backup::identity_line(&report.plan);
    let identity = identity.trim().trim_start_matches("identity").trim();
    match (identity.is_empty(), report.plan.adopt_identity) {
        (true, _) => {}
        (false, true) => {
            lines.info(identity);
        }
        (false, false) => {
            lines.hint(identity);
        }
    }
    for other in &report.plan.shared_with {
        lines.warning(crate::known::shared_name_line(
            &report.plan.compose_project,
            other,
        ));
    }
    match report.started {
        true => lines
            .info("the deployment is starting")
            .hint("`chap-devops status` shows when it answers"),
        false => lines.info("run `chap-devops up` to apply"),
    };
    if loaded_dhis2_dump(report) {
        lines.info(DHIS2_ANALYTICS_LINE);
    }
}

/// The next step after a DHIS2 database came back from its dump, which has
/// no analytics tables.
const DHIS2_ANALYTICS_LINE: &str = "the DHIS2 dump has no analytics tables; when DHIS2 \
     answers, run `chap-devops dhis2 analytics` to make them again";

/// Whether this restore loaded a DHIS2 database from a `pg_dump`.
fn loaded_dhis2_dump(report: &RestoreReport) -> bool {
    report
        .plan
        .components
        .iter()
        .any(|part| part.dump && report.components.contains(&part.service))
}
