//! Which address a new deployment publishes its ports on, and what `init`
//! says about it.

use crate::components::Components;
use crate::output::Report;
use crate::project::{BIND_ADDRESS_ENV_VAR, ENV_FILE};
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

/// The address for a `.env` this run writes: `--host`, else what the `.env`
/// it replaces or takes over says, else this machine only.
///
/// The exception is a chap-core elsewhere that calls the models back over the
/// network: a port on loopback does not answer there, so none of the models
/// would ever register.
pub(super) fn for_new_env(
    host: Option<IpAddr>,
    old: Option<IpAddr>,
    components: &Components,
) -> IpAddr {
    let network = components
        .chap_core_external
        .as_ref()
        .is_some_and(|external| external.calls_over_network(cfg!(target_os = "linux")));
    host.or(old).unwrap_or(match network {
        true => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        false => IpAddr::V4(Ipv4Addr::LOCALHOST),
    })
}

/// The warning when `--host` meets a `.env` that this run keeps and that says
/// something else.
pub(super) fn kept_env_warning(host: Option<IpAddr>, kept: Option<IpAddr>) -> Option<String> {
    let host = host?;
    (kept != Some(host)).then(|| {
        format!(
            "`.env` stays as it is, so --host {host} changes nothing; set \
             `{BIND_ADDRESS_ENV_VAR}={}` in `.env`",
            crate::dotenv::address(host)
        )
    })
}

/// The address the `.env` in `dir` sets.
pub(super) fn kept(dir: &Path) -> Option<IpAddr> {
    let body = std::fs::read_to_string(dir.join(ENV_FILE)).ok()?;
    crate::dotenv::bind_address(&body)
}

/// Who can connect, and the line of `.env` that changes it. `token` is
/// whether chap-core's API has one.
pub(super) fn lines(address: Option<IpAddr>, api: bool, token: bool, lines: &mut Report) {
    match address {
        Some(address) if address.is_loopback() => {
            lines.info(format!(
                "network: only this machine can connect; for other machines, set \
                 `{BIND_ADDRESS_ENV_VAR}=0.0.0.0` in `.env`, then run `chap-devops up`"
            ));
            return;
        }
        Some(address) if !address.is_unspecified() => lines.info(format!(
            "network: other machines can connect at {address}; `{BIND_ADDRESS_ENV_VAR}` in \
             `.env` sets the address"
        )),
        _ => lines.info(format!(
            "network: other machines can connect; for this machine only, set \
             `{BIND_ADDRESS_ENV_VAR}=127.0.0.1` in `.env`, then run `chap-devops up`"
        )),
    };
    if api && !token {
        lines.warning(
            "the API has no token, so each machine that can connect can use it; run \
             `chap-devops auth enable`",
        );
    }
}

#[cfg(test)]
mod tests;
