//! A component that cannot start because its image on this machine is old.

use crate::docker;
use crate::project::Project;
use crate::status::{ComponentState, StatusReport};
use std::collections::BTreeSet;

/// The warning for a DHIS2 that does not answer because its image is older
/// than its database. That DHIS2 is broken, not starting, so its row says so.
pub(super) fn dhis2_image(
    project: &Project,
    report: &mut StatusReport,
    running: &BTreeSet<String>,
) -> Option<String> {
    let service = crate::compose::DHIS2_SERVICE;
    let row = report.components.iter_mut().find(|row| {
        row.name == service
            && running.contains(service)
            && matches!(
                row.state,
                ComponentState::Starting | ComponentState::Unhealthy
            )
    })?;
    let logs = docker::service_logs(project, service, crate::dhis2::image::LOG_TAIL)?;
    let migration = crate::dhis2::image::unknown_migration(&logs)?;
    row.state = ComponentState::Unhealthy;
    Some(crate::dhis2::image::older_than_database(
        project, &migration,
    ))
}
