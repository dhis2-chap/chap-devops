//! Two services of one deployment on one host port: `chap-devops up` cannot start
//! both, whatever else runs on this machine.

use super::{PortClaim, first_free, ways_out};

/// One line of guidance for a port that an earlier one of `claims`, the ports
/// of one deployment, has too, or `None` when `claim` has its port alone.
///
/// Only the later of the two gets a line, because moving one of them is
/// enough. `busy` is what else a suggested port must not be.
pub fn shared_line(
    claims: &[PortClaim],
    claim: &PortClaim,
    busy: &dyn Fn(u16) -> bool,
) -> Option<String> {
    let first = claims.iter().find(|held| held.port == claim.port)?;
    if first.service == claim.service {
        return None;
    }
    let taken = |port: u16| busy(port) || claims.iter().any(|held| held.port == port);
    let suggestion = first_free(claim.port.saturating_add(1), u16::MAX, &taken);
    Some(format!(
        "{}; {}",
        both_publish(claim, first),
        ways_out(claim, suggestion)
    ))
}

/// What is wrong with two services of one deployment on one port, whether or
/// not one of them is up.
pub(super) fn both_publish(claim: &PortClaim, held: &PortClaim) -> String {
    format!(
        "port {port} (needed by {service}) is also published by {held} in this deployment, so \
         `chap-devops up` cannot start both",
        port = claim.port,
        service = claim.service,
        held = held.service,
    )
}
