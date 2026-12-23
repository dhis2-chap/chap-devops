//! Step 3: `pg_restore` into a postgres started just for this.

use super::{RestoreReport, compose};
use crate::backup::{self, PgRestore, Stage};
use crate::docker;
use crate::error::Result;
use crate::output;
use crate::project::{ENV_FILE, Project};
use std::path::Path;
use std::time::{Duration, Instant};

/// How long postgres is given to come up healthy before the restore gives up.
const POSTGRES_TIMEOUT: Duration = Duration::from_secs(180);
/// How often the wait re-reads `docker compose ps`.
const POLL: Duration = Duration::from_secs(2);
/// How many lines of a failed `pg_restore`'s stderr are printed.
const STDERR_TAIL: usize = 10;

/// Load the dump into a new database beside the current one, then put it in
/// the place of the current one.
///
/// Not `pg_restore --clean` over the current one: that drops only what the
/// dump holds. A newer chap-core adds and renames tables, their foreign keys
/// stop the drops, and a restore of the backup from before an update then ends
/// half done. A dump that does not load leaves the current database as it was.
pub(super) fn restore_database(
    project: &Project,
    archive: &Path,
    stage: &Stage,
    report: &mut RestoreReport,
) -> Result<()> {
    let Some(db) = report.plan.manifest.database.clone() else {
        return Ok(());
    };
    // The credentials of the deployment as it is now, which after a files
    // restore is the .env that came out of the archive.
    let env_body = std::fs::read_to_string(project.dir.join(ENV_FILE)).unwrap_or_default();
    let (user, name) = backup::postgres_credentials(&env_body);

    // Asked here and not taken from the plan: after `--adopt-identity`, this
    // directory names another compose project than the plan asked about.
    let up = docker::running_containers_or_why(project).map_err(|why| anyhow::anyhow!("{why}"))?;
    if !docker::running_of(&up).contains("postgres") {
        compose(
            project,
            &["up".to_string(), "-d".to_string(), "postgres".to_string()],
        )?;
    }
    wait_for_postgres(project)?;
    check_connection(project, &user)?;

    let dump = stage.path("chap_core.dump")?;
    backup::tar_extract_member_to(archive, &db.path, &dump)?;

    super::go_on()?;
    let new = new_database(&name);
    admin_sql(project, &user, &backup::sql_make_database(&new))?;
    let args = exec_args(
        "postgres",
        &["pg_restore", "-U", &user, "-d", &new, "--no-owner"],
    );
    let loaded = load(project, &args, &dump, report);
    // Ctrl-C ends the load too, and compose can call that a success.
    if let Err(err) = loaded.and_then(|()| super::go_on()) {
        let _ = admin_sql(project, &user, &backup::sql_drop_database(&new));
        return Err(err.context(format!("the {name} database was not changed")));
    }
    report.half_done = Some(format!(
        "the {name} database can be missing, with its restored data in `{new}`"
    ));
    admin_sql(project, &user, &backup::sql_replace_database(&name, &new))?;
    report.half_done = None;
    report.database = true;
    super::datasets::restore_datasets(project, archive, stage, report)
}

/// The database that a restore of `name` loads the dump into.
fn new_database(name: &str) -> String {
    format!("{name}_restore")
}

/// Run `statements` on the `postgres` database, which is there whatever
/// happens to chap-core's own.
fn admin_sql(project: &Project, user: &str, statements: &[String]) -> Result<()> {
    let mut cmd = vec![
        "psql",
        "-U",
        user,
        "-d",
        "postgres",
        "-v",
        "ON_ERROR_STOP=1",
        "-q",
    ];
    for statement in statements {
        cmd.extend(["-c", statement]);
    }
    let (code, _, stderr) = docker::compose_output(project, &exec_args("postgres", &cmd))?;
    if code != 0 {
        return Err(anyhow::anyhow!(
            "psql failed (exit {code}): {}",
            backup::first_line(&stderr)
        ));
    }
    Ok(())
}

/// Run `pg_restore`, and read what it said.
fn load(project: &Project, args: &[String], dump: &Path, report: &mut RestoreReport) -> Result<()> {
    let piped = docker::run_compose_piped(project, args, Some(dump), None)?;
    match backup::pg_restore_outcome(piped.code, &piped.stderr) {
        PgRestore::Ok => {}
        // Exit 1 with nothing but harmless complaints, and the count that says pg_restore carried on regardless:
        // restored. See `backup::pg_restore_outcome`.
        PgRestore::Warnings => {
            report.database_warnings = backup::pg_restore_warnings(&piped.stderr);
            let said = report.database_warnings.iter();
            report
                .warnings
                .extend(said.map(|warning| format!("pg_restore: {warning}")));
        }
        PgRestore::Failed => {
            // What pg_restore said is the only useful thing here, and it says
            // it at the end, so the tail goes out before the one-line error.
            for line in backup::tail_lines(&piped.stderr, STDERR_TAIL) {
                output::warn(&line);
            }
            return Err(anyhow::anyhow!(
                "pg_restore failed (exit {}): {}",
                piped.code,
                failure_reason(&piped.stderr)
            ));
        }
    }
    Ok(())
}

/// Prove the connection before anything is dropped.
///
/// `pg_restore` reports a connection it never made as exit 1, the same code it
/// uses for a restore with harmless complaints, so a restore
/// that never reached the server is one exit code away from one that finished
/// with warnings. Asking for `select 1` first turns that into the error
/// PostgreSQL actually gave: the wrong role, or a server still starting up. It
/// asks the `postgres` database, because a restore that stopped at the wrong
/// moment leaves none of its own.
fn check_connection(project: &Project, user: &str) -> Result<()> {
    let args = exec_args(
        "postgres",
        &["psql", "-U", user, "-d", "postgres", "-tAc", "select 1"],
    );
    let (code, _, stderr) = docker::compose_output(project, &args)?;
    if code != 0 {
        return Err(anyhow::anyhow!(
            "postgres could not be reached as {user} (psql exited {code}): {}; \
             pg_restore did not run",
            backup::first_line(&stderr)
        ));
    }
    Ok(())
}

/// The line of a failed `pg_restore` that says why: the first error that
/// lost something, with the statement it came from, else the last error it
/// reported, else the last thing it printed at all.
pub(super) fn failure_reason(stderr: &str) -> String {
    let errors = backup::pg_restore_error_entries(stderr);
    if let Some(error) = errors.iter().find(|error| !error.is_harmless()) {
        return match &error.command {
            Some(command) => format!("{} (while running `{command}`)", error.message),
            None => error.message.clone(),
        };
    }
    errors
        .last()
        .map(|error| error.message.clone())
        .or_else(|| backup::tail_lines(stderr, 1).pop())
        .unwrap_or_else(|| "no output".to_string())
}

/// `exec -T <service> <cmd..>`, the form that needs no terminal.
pub(super) fn exec_args(service: &str, cmd: &[&str]) -> Vec<String> {
    let mut args = vec!["exec".to_string(), "-T".to_string(), service.to_string()];
    args.extend(cmd.iter().map(|s| (*s).to_string()));
    args
}

/// Poll `docker compose ps` until postgres reports healthy.
fn wait_for_postgres(project: &Project) -> Result<()> {
    let started = Instant::now();
    let args = ["ps".to_string(), "--format".to_string(), "json".to_string()];
    loop {
        super::go_on()?;
        if let Ok((0, stdout, _)) = docker::compose_output(project, &args)
            && docker::service_is_healthy(&stdout, "postgres")
        {
            return Ok(());
        }
        if started.elapsed() >= POSTGRES_TIMEOUT {
            return Err(anyhow::anyhow!(
                "postgres did not become healthy within {} seconds; \
                 look at `chap-devops logs postgres`",
                POSTGRES_TIMEOUT.as_secs()
            ));
        }
        std::thread::sleep(POLL);
    }
}
