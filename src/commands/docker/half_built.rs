//! An empty DHIS2 database that DHIS2 has not finished building.
//!
//! On an empty database, DHIS2 first makes its base tables and commits them.
//! Then it runs its migrations in one transaction. A stop between the two
//! leaves the base tables with no recorded migration, and the next DHIS2
//! makes a different choice on such a database: its migration fails, on this
//! start and on each later one. A database restored from a dump has its
//! migrations recorded, so a stop does no harm there.

use super::note;
use crate::cli::DownArgs;
use crate::commands::Ctx;
use crate::compose::DHIS2_SERVICE;
use crate::docker;
use crate::error::Result;
use crate::project::Project;
use crate::status::{ComponentState, StatusReport};
use std::collections::BTreeSet;
use std::io::{BufRead, IsTerminal, Write};

/// How much of the DHIS2 log is read. The stack traces around the line that
/// matters are some hundred lines each.
const LOG_TAIL: usize = 5000;

/// What `down` says before it asks.
const STILL_BUILDING: &str = "DHIS2 is still building its empty database; if you stop it now, it \
     may not start again on that database";

/// Whether the database is between its base tables and its first recorded
/// migration.
fn half_built(project: &Project) -> bool {
    docker::dhis2_migrations(project)
        .is_some_and(|(tables, migrations)| is_half_built(tables, migrations))
}

pub(super) fn is_half_built(tables: u64, migrations: u64) -> bool {
    // PostGIS and Flyway make a table each before DHIS2 makes one.
    tables > 2 && migrations == 0
}

/// How to get a new empty database. Only its own volume goes: chap-core and
/// the models keep their data.
fn way_out(project: &Project) -> String {
    let volume = project
        .prefixed_volume(crate::compose::render::DHIS2_DB_VOLUME)
        .unwrap_or_else(|| crate::compose::render::DHIS2_DB_VOLUME.to_string());
    format!("`docker volume rm {volume}`")
}

/// Before a `down` that keeps the volumes: ask when it would stop DHIS2 in
/// the middle of building its database.
///
/// Returns the warning for after the stop. A run with nobody to ask goes on:
/// the database holds nothing yet, and the warning names the way out.
pub(super) fn before_down(
    ctx: &Ctx,
    project: &Project,
    args: &DownArgs,
    before: &[docker::Container],
) -> Result<Option<String>> {
    if args.volumes || !before.iter().any(|c| c.service == DHIS2_SERVICE) || !half_built(project) {
        return Ok(None);
    }
    // On a database that is broken already, the stop is the first step of the
    // way out that `status` names.
    if docker::service_logs(project, DHIS2_SERVICE, LOG_TAIL)
        .is_some_and(|logs| migration_failed(&logs))
    {
        return Ok(None);
    }
    if !args.yes && !ctx.out.json && std::io::stdin().is_terminal() {
        note(ctx, STILL_BUILDING);
        eprint!("\nstop it anyway? [y/N] ");
        let _ = std::io::stderr().flush();
        let mut answer = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut answer)
            .map_err(|e| anyhow::anyhow!("reading the answer: {e}"))?;
        if !matches!(answer.trim(), "y" | "Y" | "yes" | "Yes") {
            return Err(anyhow::anyhow!(
                "cancelled; nothing was stopped; `chap-devops status` says when DHIS2 is up"
            ));
        }
    }
    Ok(Some(format!(
        "DHIS2 was still building its empty database, so it may not start again on it; run {} \
         before the next `chap-devops up` to build a new one",
        way_out(project)
    )))
}

/// The warning of `status` for a DHIS2 that failed on a half-built database.
/// It does not recover by itself, so its row says unhealthy, not starting.
pub(crate) fn status_warning(
    project: &Project,
    report: &mut StatusReport,
    running: &BTreeSet<String>,
) -> Option<String> {
    let row = report.components.iter_mut().find(|row| {
        row.name == DHIS2_SERVICE
            && running.contains(DHIS2_SERVICE)
            && matches!(
                row.state,
                ComponentState::Starting | ComponentState::Unhealthy
            )
    })?;
    // DHIS2 that builds the database now has the same tables, so the failure
    // in its log is what tells the two apart.
    let logs = docker::service_logs(project, DHIS2_SERVICE, LOG_TAIL)?;
    if !migration_failed(&logs) || !half_built(project) {
        return None;
    }
    row.state = ComponentState::Unhealthy;
    Some(format!(
        "the DHIS2 database is half-built, because DHIS2 stopped while it built it, so DHIS2 does \
         not start; run `chap-devops down`, then {}, then `chap-devops up` to build a new one",
        way_out(project)
    ))
}

pub(super) fn migration_failed(logs: &str) -> bool {
    logs.lines()
        .any(|line| line.contains("Migration of schema") && line.contains("failed"))
}
