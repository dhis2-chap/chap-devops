//! A chap-core that answers on this deployment's port and is not its own.

use super::{ApiHealth, StatusReport};

/// Put the name of the deployment that answered into a report whose API
/// answered from elsewhere, when another deployment on this machine publishes
/// that port. `holder` is that deployment, as [`crate::ports::other_deployments`]
/// finds it.
pub fn name_elsewhere(report: &mut StatusReport, holder: Option<&crate::ports::Deployment>) {
    if report.api_elsewhere.is_none() || holder.is_none() {
        return;
    }
    let line = answered_elsewhere(&report.api_url, report.api_port, holder);
    report.api = ApiHealth::Down {
        error: line.clone(),
    };
    report.api_elsewhere = Some(line);
}

/// The sentence for an API that answered while this deployment's chap-core
/// was not running: whose it is, when another deployment on this machine
/// publishes the port, and the two ways to put this one there instead.
pub fn answered_elsewhere(
    base: &str,
    port: u16,
    holder: Option<&crate::ports::Deployment>,
) -> String {
    match holder {
        Some(other) => format!(
            "this deployment's chap-core is not running; {base} is {name} ({dir}) answering on \
             the same port; stop it with `chap-devops -C {dir} down`, or run `chap-devops up --replace` here",
            name = other.name(),
            dir = other.dir.display(),
        ),
        None => format!(
            "this deployment's chap-core is not running; something else answers on port {port}, \
             and `chap-devops up` names it"
        ),
    }
}
