//! The datasets that chap-core stores as files, as its database lists them.

use crate::project::{ENV_FILE, Project};

/// A backup asks while chap-core is paused. A lock that it holds then stays,
/// so a wait without a limit would never end, and chap-core would stay paused.
const LOCK_TIMEOUT: &str = "PGOPTIONS=-c lock_timeout=20s";

/// The folder name of each dataset that is stored as files. Empty for a
/// chap-core that keeps its datasets in the database, which has no such
/// column, and for one that never started, which has no such table.
pub fn stored_folders(project: &Project) -> Result<Vec<String>, String> {
    let env_body = std::fs::read_to_string(project.dir.join(ENV_FILE)).unwrap_or_default();
    let (user, name) = crate::backup::postgres_credentials(&env_body);
    let args = [
        "exec",
        "-T",
        "-e",
        LOCK_TIMEOUT,
        "postgres",
        "psql",
        "-U",
        &user,
        "-d",
        &name,
        "-tAc",
        "SELECT storage_path FROM dataset WHERE storage_path IS NOT NULL",
    ]
    .map(str::to_string);
    match crate::docker::compose_output(project, &args) {
        Ok((0, stdout, _)) => Ok(parse(&stdout)),
        Ok((_, _, stderr)) if not_there(&stderr) => Ok(Vec::new()),
        Ok((code, _, stderr)) => Err(format!(
            "psql exited {code}: {}",
            crate::backup::first_line(&stderr)
        )),
        Err(err) => Err(err.to_string()),
    }
}

/// `datasets/<folder>` on each line, as the folder.
fn parse(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| line.rsplit('/').next().unwrap_or(line).to_string())
        .collect()
}

/// Whether psql says that the column or the table is not there.
fn not_there(stderr: &str) -> bool {
    ["column \"storage_path\"", "relation \"dataset\""]
        .iter()
        .any(|what| stderr.contains(&format!("{what} does not exist")))
}

#[cfg(test)]
mod tests;
