//! What a run says: its closing lines, and the errors and hints it builds
//! from what compose printed.

use super::{DEFAULT_GROUP, RunReport};
use crate::output::Report;
use crate::project::Project;
use std::path::Path;

/// The closing lines of a run. Under `-a` the log follows, and Ctrl-C is
/// the way to stop the model, so no command for that is named.
pub(super) fn say(report: &RunReport, attached: bool, lines: &mut Report) {
    let url = report.model.url.as_deref().unwrap_or("internal");
    let place = match report.group.as_deref() {
        Some(group) if group != DEFAULT_GROUP => format!(" in group {group}"),
        _ => String::new(),
    };
    match &report.wait {
        Some(wait) => lines.info(format!(
            "running {}{place} on {url} (answered in {}s)",
            report.model.id, wait.waited_s
        )),
        None => lines
            .info(format!("started {}{place} on {url}", report.model.id))
            .hint("`chap-devops ps` shows when it answers"),
    };
    for warning in &report.warnings {
        lines.warning(warning.as_str());
    }
    match (&report.chap_core, report.registered) {
        (Some(url), Some(true)) => {
            lines.info(format!("registered with {url}"));
        }
        (Some(url), Some(false)) => {
            lines.warning(format!(
                "not registered with {url}; {}",
                logs_hint(&report.project_dir, &report.model.service_id)
            ));
        }
        _ => {}
    }
    if attached {
        return;
    }
    lines.hint(format!(
        "`chap-devops stop {}{}` stops it",
        report.model.id,
        group_flag(report.group.as_deref())
    ));
    lines.hint(logs_hint(&report.project_dir, &report.model.service_id));
}

/// The `--group` that a command for `group` needs: none for the default group,
/// which is where `run`, `ps` and `stop` look without it, and none in a
/// deployment of the caller's own.
pub(super) fn group_flag(group: Option<&str>) -> String {
    match group {
        Some(group) if group != DEFAULT_GROUP => format!(" --group {group}"),
        _ => String::new(),
    }
}

/// The `logs` command for a service, with `-C` when the deployment is not
/// one the working directory is inside.
pub(super) fn logs_hint(dir: &Path, service: &str) -> String {
    let here = std::env::current_dir()
        .ok()
        .and_then(|cwd| Project::find_root(&cwd));
    match here.as_deref() == Some(dir) {
        true => format!("`chap-devops logs {service}` shows its log"),
        false => format!(
            "`chap-devops -C {} logs {service}` shows its log",
            shell_quote(&dir.to_string_lossy())
        ),
    }
}

/// `text`, quoted for a POSIX shell when it needs to be.
pub(super) fn shell_quote(text: &str) -> String {
    match text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-~".contains(c))
    {
        true => text.to_string(),
        false => format!("'{}'", text.replace('\'', r"'\''")),
    }
}

/// Why compose stopped: the last line of its stderr that says `error`, or
/// the last line with anything on it.
pub(super) fn compose_said(stderr: &str) -> Option<String> {
    stderr
        .lines()
        .map(str::trim)
        .rfind(|line| line.to_ascii_lowercase().contains("error"))
        .map(str::to_string)
        .or_else(|| last_line(stderr))
}

/// The error for a model container that did not start.
///
/// A registry says `denied` both for an image that does not exist and for a
/// private one, and the bare word gives no way out, so that case is said in
/// full. `permission denied` is the Docker socket, not the registry.
pub(super) fn start_failure(service: &str, image: &str, said: Option<&str>, again: &str) -> String {
    let lower = said.unwrap_or_default().to_ascii_lowercase();
    if lower.contains("denied") && !lower.contains("permission denied") {
        let login = match crate::compose::is_local_image(image) {
            true => "docker login".to_string(),
            false => format!(
                "docker login {}",
                image.split('/').next().unwrap_or_default()
            ),
        };
        return format!(
            "{service} did not start: the registry answered `denied` for {image}, so the image \
             does not exist or is private; check the reference, or run `{login}`, then \
             `{again}` tries again"
        );
    }
    format!(
        "{service} did not start ({}); fix that, then `{again}` tries again",
        said.unwrap_or("docker compose failed")
    )
}

/// The last line of `text` with anything on it.
pub(super) fn last_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .map(str::to_string)
}
